//! Hosted team policy: validation for `team.json`, `hosting.json` and bot avatars, and the
//! gate that decides how a delegated item may run. No Rattle mirror exists for this module.

use crate::policy_gate::{assert_no_raw_bot_secrets, validate_bot_slug, PolicyGateError};
use jeo_bot_types::{
    parse_execution_mode, HostingConfigFile, PhoneAccess, RouteRule, TeamApproval, TeamConfigFile,
    TeamWorker, WorkerPool, BOT_AVATAR_IDS, HOSTING_CONFIG_VERSION, HOST_TARGET,
    MAX_DEVICE_TTL_DAYS, MAX_OUTLIER_FAILURES, MAX_OUTLIER_REST_SECS, MAX_RULE_TARGETS,
    MAX_RULE_TERMS, MAX_RULE_TERM_CHARS, MAX_TEAM_INSTRUCTIONS_CHARS, MAX_TEAM_ITEMS,
    MAX_TEAM_ITEM_TIMEOUT_SECS, MAX_TEAM_NAME_CHARS, MAX_TEAM_PARALLEL, MAX_TEAM_POOLS,
    MAX_TEAM_PRIORITY, MAX_TEAM_RETRIES, MAX_TEAM_RULES, MAX_TEAM_SKILL_CHARS, MAX_TEAM_WORKERS,
    MAX_TEAM_WORKER_HINT_CHARS, MAX_TEAM_WORKER_SKILLS, MAX_TEAM_WORKER_TITLE_CHARS,
    MIN_DEVICE_TTL_DAYS, MIN_OUTLIER_REST_SECS, MIN_TEAM_ITEM_TIMEOUT_SECS, PHONE_HTTPS_PORTS,
    TEAM_CONFIG_VERSION, TEAM_POOL,
};
use std::fmt::Display;
use std::ops::RangeInclusive;
use thiserror::Error;

const MAX_HOST_LEN: usize = 253;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TeamPolicyError {
    #[error("invalid team settings: {0}")]
    InvalidTeam(String),
    /// The page has a sentence for each `reason`.
    #[error("invalid hosting settings: {message}")]
    InvalidHosting {
        reason: &'static str,
        message: String,
    },
    #[error("unknown avatar (expected one of: {})", BOT_AVATAR_IDS.join(", "))]
    InvalidAvatar,
    #[error("{0}")]
    PolicyGate(#[from] PolicyGateError),
}

/// How a delegated item may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DelegationGate {
    /// Chat role, no confirmation.
    Chat,
    /// Chat role, waits for the owner first.
    ChatNeedsConfirm,
    /// Coding role; always waits for the owner first.
    CodingNeedsConfirm,
}

impl DelegationGate {
    pub const fn needs_confirm(self) -> bool {
        !matches!(self, Self::Chat)
    }

    pub const fn is_coding(self) -> bool {
        matches!(self, Self::CodingNeedsConfirm)
    }
}

/// Decide how `worker` may run an item. The coding role needs `allow_coding` on the roster
/// entry and never skips the owner's confirmation; anything else is forced to the chat role.
/// `TeamApproval::Plan` is a gate on the whole run, so it adds nothing per item.
pub fn decide_delegation(
    worker: &TeamWorker,
    wants_coding: bool,
    approval: TeamApproval,
) -> DelegationGate {
    if wants_coding && worker.allow_coding {
        return DelegationGate::CodingNeedsConfirm;
    }
    match approval {
        TeamApproval::EveryItem => DelegationGate::ChatNeedsConfirm,
        TeamApproval::CodingOnly | TeamApproval::Plan => DelegationGate::Chat,
    }
}

pub fn validate_bot_avatar(avatar: &str) -> Result<(), TeamPolicyError> {
    if BOT_AVATAR_IDS.contains(&avatar) {
        Ok(())
    } else {
        Err(TeamPolicyError::InvalidAvatar)
    }
}

pub fn validate_team_config(cfg: &TeamConfigFile) -> Result<(), TeamPolicyError> {
    assert_no_raw_bot_secrets(&to_value(cfg).map_err(TeamPolicyError::InvalidTeam)?)?;
    check_team(cfg).map_err(TeamPolicyError::InvalidTeam)
}

fn check_team(cfg: &TeamConfigFile) -> Result<(), String> {
    check_version(cfg.version, TEAM_CONFIG_VERSION)?;
    if let Some(host) = &cfg.host_slug {
        validate_bot_slug(host).map_err(|e| format!("host: {e}"))?;
    } else if cfg.enabled {
        return Err("pick a host bot before turning team mode on".to_string());
    }
    check_range("max_items", cfg.max_items, 1..=MAX_TEAM_ITEMS)?;
    check_range("max_parallel", cfg.max_parallel, 1..=MAX_TEAM_PARALLEL)?;
    check_range("max_retries", cfg.max_retries, 0..=MAX_TEAM_RETRIES)?;
    check_range(
        "item_timeout_secs",
        cfg.item_timeout_secs,
        MIN_TEAM_ITEM_TIMEOUT_SECS..=MAX_TEAM_ITEM_TIMEOUT_SECS,
    )?;
    check_range("min_confidence_pct", cfg.min_confidence_pct, 0..=100)?;
    for (name, text) in [
        ("host_instructions", &cfg.host_instructions),
        ("synthesis_instructions", &cfg.synthesis_instructions),
    ] {
        check_text(name, text, MAX_TEAM_INSTRUCTIONS_CHARS, true)?;
    }
    if cfg.workers.len() > MAX_TEAM_WORKERS {
        return Err(format!(
            "a team can have at most {MAX_TEAM_WORKERS} workers"
        ));
    }
    for (idx, worker) in cfg.workers.iter().enumerate() {
        let slug = &worker.slug;
        validate_bot_slug(slug).map_err(|e| format!("worker {}: {e}", idx + 1))?;
        if cfg.is_host(slug) {
            return Err(format!("'@{slug}' is the host and cannot also be a worker"));
        }
        if cfg.workers[..idx].iter().any(|w| &w.slug == slug) {
            return Err(format!("'@{slug}' is listed twice"));
        }
        check_worker(worker).map_err(|e| format!("worker '@{slug}': {e}"))?;
    }
    check_range("failures", cfg.outlier.failures, 0..=MAX_OUTLIER_FAILURES)?;
    check_range(
        "rest_secs",
        cfg.outlier.rest_secs,
        MIN_OUTLIER_REST_SECS..=MAX_OUTLIER_REST_SECS,
    )?;
    check_pools(cfg)?;
    check_rules(cfg)
}

fn check_pools(cfg: &TeamConfigFile) -> Result<(), String> {
    if cfg.pools.len() > MAX_TEAM_POOLS {
        return Err(format!("a team can have at most {MAX_TEAM_POOLS} groups"));
    }
    for (idx, pool) in cfg.pools.iter().enumerate() {
        let taken = cfg.pools[..idx].iter().map(|p| p.name.as_str());
        check_name(&pool.name, taken).map_err(|e| format!("group {}: {e}", idx + 1))?;
        check_pool(cfg, pool).map_err(|e| format!("group '{}': {e}", pool.name))?;
    }
    Ok(())
}

fn check_pool(cfg: &TeamConfigFile, pool: &WorkerPool) -> Result<(), String> {
    // `send_to` could not tell these apart from the whole team, the host or a worker.
    if [TEAM_POOL, HOST_TARGET].contains(&pool.name.to_lowercase().as_str())
        || pool.name.starts_with('@')
    {
        return Err("this name is reserved; pick another one".to_string());
    }
    if pool.workers.is_empty() || pool.workers.len() > MAX_TEAM_WORKERS {
        return Err(format!("needs 1 to {MAX_TEAM_WORKERS} workers"));
    }
    for (idx, slug) in pool.workers.iter().enumerate() {
        check_on_roster(cfg, slug)?;
        if pool.workers[..idx].contains(slug) {
            return Err(format!("'@{slug}' is listed twice"));
        }
    }
    check_range("max_parallel", pool.max_parallel, 1..=MAX_TEAM_PARALLEL)
}

fn check_rules(cfg: &TeamConfigFile) -> Result<(), String> {
    if cfg.rules.len() > MAX_TEAM_RULES {
        return Err(format!("a team can have at most {MAX_TEAM_RULES} rules"));
    }
    for (idx, rule) in cfg.rules.iter().enumerate() {
        let taken = cfg.rules[..idx].iter().map(|r| r.name.as_str());
        check_name(&rule.name, taken).map_err(|e| format!("rule {}: {e}", idx + 1))?;
        check_rule(cfg, rule).map_err(|e| format!("rule '{}': {e}", rule.name))?;
    }
    let mut before_last = cfg.rules.iter().filter(|r| r.enabled).rev().skip(1);
    match before_last.find(|r| r.when.is_catch_all()) {
        Some(rule) => Err(format!("rules after '{}' can never match", rule.name)),
        None => Ok(()),
    }
}

fn check_rule(cfg: &TeamConfigFile, rule: &RouteRule) -> Result<(), String> {
    for (field, terms) in [
        ("keywords", &rule.when.keywords),
        ("skills", &rule.when.skills),
    ] {
        if terms.len() > MAX_RULE_TERMS {
            return Err(format!("{field} can have at most {MAX_RULE_TERMS} entries"));
        }
        for term in terms {
            if term.trim().is_empty() {
                return Err(format!("{field} must not be blank"));
            }
            check_text(field, term, MAX_RULE_TERM_CHARS, false)?;
        }
    }
    if rule.send_to.is_empty() || rule.send_to.len() > MAX_RULE_TARGETS {
        return Err(format!("send_to needs 1 to {MAX_RULE_TARGETS} targets"));
    }
    for target in &rule.send_to {
        if let Some(slug) = target.strip_prefix('@') {
            if cfg.is_host(slug) {
                return Err(format!("send_to: write '{HOST_TARGET}' for the host bot"));
            }
            check_on_roster(cfg, slug).map_err(|e| format!("send_to: {e}"))?;
        } else if ![TEAM_POOL, HOST_TARGET].contains(&target.as_str())
            && !cfg.pools.iter().any(|p| p.name == *target)
        {
            check_text("send_to", target, MAX_TEAM_NAME_CHARS, false)?;
            return Err(format!("send_to: there is no group '{target}'"));
        }
    }
    Ok(())
}

fn check_on_roster(cfg: &TeamConfigFile, slug: &str) -> Result<(), String> {
    validate_bot_slug(slug).map_err(|e| e.to_string())?;
    match cfg.worker(slug) {
        Some(_) => Ok(()),
        None => Err(format!("'@{slug}' is not on the team")),
    }
}

/// Names of rules and groups: short, on one line and unique, ignoring case.
fn check_name<'a>(name: &str, mut taken: impl Iterator<Item = &'a str>) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("needs a name".to_string());
    }
    check_text("name", name, MAX_TEAM_NAME_CHARS, false)?;
    if taken.any(|t| t.to_lowercase() == name.to_lowercase()) {
        return Err(format!("the name '{name}' is used twice"));
    }
    Ok(())
}

fn check_worker(worker: &TeamWorker) -> Result<(), String> {
    check_range("priority", worker.priority, 0..=MAX_TEAM_PRIORITY)?;
    check_range("max_parallel", worker.max_parallel, 1..=MAX_TEAM_PARALLEL)?;
    check_text("title", &worker.title, MAX_TEAM_WORKER_TITLE_CHARS, false)?;
    check_text(
        "use_when",
        &worker.use_when,
        MAX_TEAM_WORKER_HINT_CHARS,
        true,
    )?;
    check_text(
        "avoid_when",
        &worker.avoid_when,
        MAX_TEAM_WORKER_HINT_CHARS,
        true,
    )?;
    if worker.skills.len() > MAX_TEAM_WORKER_SKILLS {
        return Err(format!(
            "at most {MAX_TEAM_WORKER_SKILLS} skills are allowed"
        ));
    }
    for skill in &worker.skills {
        if skill.trim().is_empty() {
            return Err("skills must not be blank".to_string());
        }
        check_text("skill", skill, MAX_TEAM_SKILL_CHARS, false)?;
    }
    if let Some(mode) = &worker.mode {
        parse_execution_mode(mode).map_err(|e| format!("mode: {e}"))?;
    }
    Ok(())
}

pub fn validate_hosting_config(cfg: &HostingConfigFile) -> Result<(), TeamPolicyError> {
    assert_no_raw_bot_secrets(&to_value(cfg).map_err(|e| bad_hosting("file", e))?)?;
    check_version(cfg.version, HOSTING_CONFIG_VERSION).map_err(|e| bad_hosting("file", e))?;
    check_range(
        "device_ttl_days",
        cfg.device_ttl_days,
        MIN_DEVICE_TTL_DAYS..=MAX_DEVICE_TTL_DAYS,
    )
    .map_err(|e| bad_hosting("days", e))?;
    if let Some(origin) = &cfg.public_origin {
        check_public_origin(origin)?;
    }
    if let Some(phone) = &cfg.phone {
        check_phone_access(phone, cfg.public_origin.as_deref())
            .map_err(|e| bad_hosting("file", format!("phone: {e}")))?;
    }
    Ok(())
}

/// Only JeoBts writes this block, always together with the address it belongs to.
fn check_phone_access(phone: &PhoneAccess, public_origin: Option<&str>) -> Result<(), String> {
    if !PHONE_HTTPS_PORTS.contains(&phone.https_port) {
        return Err(format!(
            "https_port must be one of {PHONE_HTTPS_PORTS:?} (found {})",
            phone.https_port
        ));
    }
    if phone.local_port == 0 {
        return Err("local_port must not be 0".to_string());
    }
    let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
    if !(phone.owner.is_empty() || phone.owner.len() == 32 && phone.owner.bytes().all(hex)) {
        return Err("owner must be empty or 32 lower-case hex characters".to_string());
    }
    if phone.host.contains(':') || public_origin != Some(phone.origin().as_str()) {
        return Err(
            "host and https_port must give public_origin; without this block, any address is fine"
                .to_string(),
        );
    }
    Ok(())
}

fn bad_hosting(reason: &'static str, message: impl Into<String>) -> TeamPolicyError {
    TeamPolicyError::InvalidHosting {
        reason,
        message: message.into(),
    }
}

/// Tidy what people paste: surrounding spaces, capitals, one trailing slash and the default
/// port, none of which a browser sends in `Origin`. The result still has to pass
/// `validate_hosting_config`.
pub fn normalize_public_origin(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    let lower = lower.strip_suffix('/').unwrap_or(&lower);
    lower.strip_suffix(":443").unwrap_or(lower).to_string()
}

/// Accept exactly `https://host[:port]`, spelled the way a browser spells `Origin`.
fn check_public_origin(origin: &str) -> Result<(), TeamPolicyError> {
    const SHAPE: &str =
        "public_origin must look like https://bots.example.com or https://bots.example.com:8443";
    let Some(authority) = origin.strip_prefix("https://") else {
        return Err(bad_hosting("https", format!("{SHAPE} (https is required)")));
    };
    if origin.bytes().any(|b| b.is_ascii_uppercase()) {
        return Err(bad_hosting("host", "public_origin must be lower-case"));
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    if let Some(port) = port {
        let canonical = port.parse::<u16>().ok().filter(|p| *p > 0);
        if canonical.map(|p| p.to_string()).as_deref() != Some(port) {
            return Err(bad_hosting(
                "port",
                format!("{SHAPE} (port must be 1-65535)"),
            ));
        }
        if port == "443" {
            return Err(bad_hosting(
                "port",
                "leave out ':443' in public_origin; browsers never send it",
            ));
        }
    }
    let labels: Vec<&str> = host.split('.').collect();
    let valid_label = |l: &&str| {
        (1..=63).contains(&l.len())
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    if host.len() > MAX_HOST_LEN || !labels.iter().all(valid_label) {
        return Err(bad_hosting(
            "host",
            format!("{SHAPE} (no path, user name, wildcard or special characters)"),
        ));
    }
    let last = labels[labels.len() - 1];
    // Browsers read a host whose last label is a number as an IPv4 address.
    let numeric = last.bytes().all(|b| b.is_ascii_digit())
        || last
            .strip_prefix("0x")
            .is_some_and(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()));
    if numeric {
        return Err(bad_hosting(
            "ip",
            "public_origin must be a host name, not an IP address",
        ));
    }
    if last == "localhost" {
        return Err(bad_hosting(
            "localhost",
            "public_origin must not be localhost",
        ));
    }
    Ok(())
}

fn to_value<T: serde::Serialize>(cfg: &T) -> Result<serde_json::Value, String> {
    serde_json::to_value(cfg).map_err(|e| e.to_string())
}

fn check_version(found: u32, supported: u32) -> Result<(), String> {
    if found == supported {
        Ok(())
    } else {
        Err(format!(
            "unsupported version {found} (expected {supported})"
        ))
    }
}

fn check_range<T: PartialOrd + Display>(
    name: &str,
    value: T,
    allowed: RangeInclusive<T>,
) -> Result<(), String> {
    if allowed.contains(&value) {
        return Ok(());
    }
    Err(format!(
        "{name} must be between {} and {} (found {value})",
        allowed.start(),
        allowed.end()
    ))
}

fn check_text(name: &str, text: &str, max_chars: usize, multiline: bool) -> Result<(), String> {
    if text.chars().count() > max_chars {
        return Err(format!("{name} must be at most {max_chars} characters"));
    }
    if text
        .chars()
        .any(|c| c.is_control() && !(multiline && matches!(c, '\n' | '\r' | '\t')))
    {
        return Err(format!("{name} contains control characters"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_types::{team_templates, RequestLang, RouteMatch, TeamRouting};

    fn worker(slug: &str) -> TeamWorker {
        TeamWorker {
            slug: slug.into(),
            ..TeamWorker::default()
        }
    }

    fn team() -> TeamConfigFile {
        TeamConfigFile {
            enabled: true,
            host_slug: Some("jeo".into()),
            workers: vec![worker("nubi"), worker("tok")],
            ..TeamConfigFile::default()
        }
    }

    fn team_error(edit: impl FnOnce(&mut TeamConfigFile)) -> String {
        let mut cfg = team();
        edit(&mut cfg);
        validate_team_config(&cfg)
            .expect_err("config must be rejected")
            .to_string()
    }

    #[test]
    fn coding_always_waits_and_needs_allow_coding() {
        for allow_coding in [false, true] {
            let w = TeamWorker {
                allow_coding,
                ..worker("dalkak")
            };
            for wants_coding in [false, true] {
                for approval in TeamApproval::ALL {
                    let gate = decide_delegation(&w, wants_coding, *approval);
                    assert_eq!(gate.is_coding(), allow_coding && wants_coding);
                    if gate.is_coding() || *approval == TeamApproval::EveryItem {
                        assert!(gate.needs_confirm());
                    } else {
                        assert_eq!(gate, DelegationGate::Chat);
                    }
                }
            }
        }
    }

    #[test]
    fn default_and_filled_team_configs_are_valid() {
        validate_team_config(&TeamConfigFile::default()).expect("default");
        validate_team_config(&team()).expect("filled");
        let templates = team_templates();
        let from_templates = TeamConfigFile {
            host_slug: Some(templates[0].id.into()),
            workers: templates[1..].iter().map(|t| t.to_worker()).collect(),
            ..TeamConfigFile::default()
        };
        validate_team_config(&from_templates).expect("templates");
        for t in &templates {
            validate_bot_slug(t.id).expect("template id is a slug");
            validate_bot_avatar(t.avatar).expect("template avatar");
            let soul = serde_json::Value::String(t.soul.to_string());
            assert_no_raw_bot_secrets(&soul).expect("soul has no secret-looking line");
        }
    }

    #[test]
    fn team_config_reports_readable_problems() {
        assert!(team_error(|c| c.host_slug = None).contains("pick a host"));
        assert!(team_error(|c| c.host_slug = Some("Bad Slug".into())).contains("host"));
        assert!(team_error(|c| c.workers.push(worker("jeo"))).contains("is the host"));
        assert!(team_error(|c| c.workers.push(worker("nubi"))).contains("listed twice"));
        assert!(team_error(|c| c.workers.push(worker(""))).contains("worker 3"));
        assert!(team_error(|c| c.version = 2).contains("unsupported version 2"));
        assert!(team_error(|c| {
            c.workers = (0..=MAX_TEAM_WORKERS)
                .map(|i| worker(&format!("w{i}")))
                .collect();
        })
        .contains("at most 16"));
        assert!(team_error(|c| c.workers[0].skills = vec!["  ".into()]).contains("blank"));
        assert!(team_error(|c| c.workers[0].title = "a\u{7}b".into()).contains("control"));
        assert!(team_error(|c| c.workers[0].title = "a\nb".into()).contains("control"));
        assert!(team_error(|c| c.workers[0].mode = Some("nonsense".into())).contains("mode"));
        assert!(team_error(|c| c.host_instructions = "가".repeat(2_001)).contains("2000"));

        let mut ok = team();
        ok.host_instructions = "가".repeat(2_000);
        ok.synthesis_instructions = "line one\nline two\n".into();
        ok.workers[0].mode = Some("router:fast".into());
        validate_team_config(&ok).expect("limits are inclusive");
    }

    #[test]
    fn team_numbers_are_bounded_on_both_sides() {
        type Edit = fn(&mut TeamConfigFile);
        let bad: [(&str, Edit); 10] = [
            ("max_items", |c| c.max_items = 0),
            ("max_items", |c| c.max_items = 9),
            ("max_parallel", |c| c.max_parallel = 0),
            ("max_parallel", |c| c.max_parallel = 4),
            ("max_retries", |c| c.max_retries = 3),
            ("item_timeout_secs", |c| c.item_timeout_secs = 29),
            ("item_timeout_secs", |c| c.item_timeout_secs = 601),
            ("min_confidence_pct", |c| c.min_confidence_pct = 101),
            ("priority", |c| c.workers[0].priority = 11),
            ("max_parallel", |c| c.workers[0].max_parallel = 4),
        ];
        for (field, edit) in bad {
            assert!(team_error(edit).contains(field), "{field}");
        }
    }

    /// The example with everything set from the routing design.
    const FULL_EXAMPLE: &str = r#"{
      "version": 1, "enabled": true, "host_slug": "jeo",
      "workers": [
        {"slug": "dalkak", "title": "Coder", "skills": ["code", "bug", "코드", "버그"], "allow_coding": true},
        {"slug": "kkom", "title": "Reviewer", "skills": ["review", "검토"]},
        {"slug": "kkom2", "title": "Second reviewer", "skills": ["review", "검토"], "priority": 3},
        {"slug": "tok", "title": "Writer", "skills": ["email", "메일"]}
      ],
      "pools": [
        {"name": "reviewers", "workers": ["kkom", "kkom2"], "lb": "least_busy", "max_parallel": 2}
      ],
      "rules": [
        {"name": "Contracts", "when": {"keywords": ["contract", "계약서"]}, "send_to": ["reviewers", "@tok"]},
        {"name": "English mail", "when": {"skills": ["email"], "lang": "other"}, "send_to": ["@tok"]}
      ]
    }"#;

    fn full() -> TeamConfigFile {
        serde_json::from_str(FULL_EXAMPLE).expect("design example")
    }

    #[test]
    fn the_design_examples_are_valid_teams() {
        let cfg = full();
        validate_team_config(&cfg).expect("everything set");
        assert_eq!(cfg.pools[0].lb, TeamRouting::LeastBusy);
        assert_eq!(cfg.rules[1].when.lang, Some(RequestLang::Other));
        let zero = r#"{"enabled": true, "host_slug": "jeo", "workers": [{"slug": "scout"}, {"slug": "dev"}]}"#;
        validate_team_config(&serde_json::from_str(zero).expect("json")).expect("zero config");

        // The cleaned-up team is valid whoever leaves; without the clean-up it is not.
        for slug in ["kkom", "kkom2", "tok"] {
            let mut left = cfg.clone();
            assert!(!left.remove_worker(slug).is_empty(), "{slug}");
            validate_team_config(&left).unwrap_or_else(|e| panic!("{slug}: {e}"));
            let mut careless = cfg.clone();
            careless.workers.retain(|w| w.slug != slug);
            let err = validate_team_config(&careless).expect_err(slug);
            assert!(err.to_string().contains(&format!("'@{slug}' is not on")));
        }
    }

    #[test]
    fn rules_and_groups_are_bounded() {
        fn pool(name: &str) -> WorkerPool {
            WorkerPool {
                name: name.into(),
                workers: vec!["kkom".into()],
                ..WorkerPool::default()
            }
        }
        fn rule(name: &str) -> RouteRule {
            RouteRule {
                name: name.into(),
                when: RouteMatch {
                    keywords: vec!["x".into()],
                    ..RouteMatch::default()
                },
                send_to: vec!["host".into()],
                ..RouteRule::default()
            }
        }
        fn many<T>(n: usize, make: impl Fn(&str) -> T) -> Vec<T> {
            (0..n).map(|i| make(&format!("n{i}"))).collect()
        }
        let long = "가".repeat(48);

        let mut max = full();
        max.pools = many(MAX_TEAM_POOLS, pool);
        max.pools[0].name = long.clone();
        max.pools[0].max_parallel = 3;
        max.rules = many(MAX_TEAM_RULES, rule);
        max.rules[0].name = long.clone();
        max.rules[0].when.keywords = (0..16).map(|i| format!("{i}")).collect();
        max.rules[0].when.skills = vec![long.clone()];
        max.rules[0].send_to = vec![long, "@tok".into(), "team".into(), "host".into()];
        max.outlier.failures = 10;
        max.outlier.rest_secs = 1_800;
        validate_team_config(&max).expect("limits are inclusive");
        max.outlier.failures = 0;
        max.outlier.rest_secs = 10;
        validate_team_config(&max).expect("lower limits too");

        type Edit = fn(&mut TeamConfigFile);
        let bad: [(&str, Edit); 27] = [
            ("between 0 and 10", |c| c.outlier.failures = 11),
            ("between 10 and 1800", |c| c.outlier.rest_secs = 9),
            ("between 10 and 1800", |c| c.outlier.rest_secs = 1_801),
            ("at most 8 groups", |c| c.pools = many(9, pool)),
            ("at most 16 rules", |c| c.rules = many(17, rule)),
            ("group 1: needs a name", |c| c.pools[0].name = " ".into()),
            ("at most 48", |c| c.pools[0].name = "x".repeat(49)),
            ("control", |c| c.pools[0].name = "a\nb".into()),
            ("used twice", |c| c.pools.push(pool("Reviewers"))),
            ("reserved", |c| c.pools.push(pool("Team"))),
            ("reserved", |c| c.pools.push(pool("host"))),
            ("reserved", |c| c.pools.push(pool("@kkom"))),
            ("needs 1 to 16", |c| c.pools[0].workers.clear()),
            ("listed twice", |c| c.pools[0].workers.push("kkom".into())),
            ("'@ghost' is not on", |c| {
                c.pools[0].workers.push("ghost".into())
            }),
            ("'@jeo' is not on", |c| {
                c.pools[0].workers.push("jeo".into())
            }),
            ("max_parallel", |c| c.pools[0].max_parallel = 0),
            ("max_parallel", |c| c.pools[0].max_parallel = 4),
            ("rule 1: needs a name", |c| c.rules[0].name.clear()),
            ("used twice", |c| c.rules[1].name = "contracts".into()),
            ("keywords can have at most 16", |c| {
                c.rules[0].when.keywords = vec!["x".into(); 17]
            }),
            ("skills must not be blank", |c| {
                c.rules[0].when.skills = vec![" ".into()]
            }),
            ("at most 48", |c| {
                c.rules[0].when.skills = vec!["x".repeat(49)]
            }),
            ("needs 1 to 4 targets", |c| c.rules[0].send_to.clear()),
            ("needs 1 to 4 targets", |c| {
                c.rules[0].send_to = vec!["host".into(); 5]
            }),
            ("no group 'Reviewers'", |c| {
                c.rules[0].send_to = vec!["Reviewers".into()]
            }),
            ("write 'host'", |c| c.rules[0].send_to = vec!["@jeo".into()]),
        ];
        for (text, edit) in bad {
            let mut cfg = full();
            edit(&mut cfg);
            let err = validate_team_config(&cfg).expect_err(text).to_string();
            assert!(err.contains(text), "{text}: {err}");
        }
    }

    #[test]
    fn a_default_rule_must_be_the_last_enabled_one() {
        let mut cfg = full();
        cfg.rules[0].when = RouteMatch::default();
        let err = validate_team_config(&cfg).expect_err("hides a rule");
        assert!(err
            .to_string()
            .contains("rules after 'Contracts' can never match"));
        cfg.rules[1].enabled = false;
        validate_team_config(&cfg).expect("the rule behind it is switched off");
        cfg.rules[1].enabled = true;
        cfg.rules[0].enabled = false;
        validate_team_config(&cfg).expect("the default rule is switched off");
        cfg.rules[0].enabled = true;
        cfg.rules.swap(0, 1);
        validate_team_config(&cfg).expect("last is where it belongs");
    }

    #[test]
    fn secrets_in_settings_are_rejected_without_echo() {
        let err = team_error(|c| {
            c.host_instructions = "use sk-ant-api03-SUPERSECRETVALUE123456".into();
        });
        assert!(!err.contains("SUPERSECRETVALUE"), "{err}");
    }

    #[test]
    fn avatars_are_limited_to_known_ids() {
        for id in BOT_AVATAR_IDS {
            validate_bot_avatar(id).expect("known avatar");
        }
        for bad in [
            "",
            "Jeo",
            "../jeo",
            "jeo.webp",
            "data:image/png;base64,AAAA",
        ] {
            assert_eq!(
                validate_bot_avatar(bad),
                Err(TeamPolicyError::InvalidAvatar)
            );
        }
    }

    fn hosting(origin: &str) -> Result<(), TeamPolicyError> {
        validate_hosting_config(&HostingConfigFile {
            public_origin: Some(origin.into()),
            ..HostingConfigFile::default()
        })
    }

    #[test]
    fn public_origin_accepts_only_an_exact_https_host() {
        for ok in [
            "https://bots.example.com",
            "https://bots.example.com:8443",
            "https://my-mac.tail1234.ts.net",
            "https://xn--9n2bp8q.kr",
            "https://a1.example.com",
        ] {
            hosting(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
        }
        for bad in [
            "",
            "https://",
            "http://bots.example.com",
            "HTTPS://bots.example.com",
            "https://Bots.example.com",
            "https://bots.example.com/",
            "https://bots.example.com/app",
            "https://bots.example.com?x=1",
            "https://bots.example.com#x",
            "https://user@bots.example.com",
            "https://user:pw@bots.example.com",
            "https://*.example.com",
            "https://bots.example.com:",
            "https://bots.example.com:0",
            "https://bots.example.com:070",
            "https://bots.example.com:65536",
            "https://bots.example.com:443",
            "https://bots..example.com",
            "https://bots.example.com.",
            "https://-bots.example.com",
            "https://bots_x.example.com",
            "https://한글.kr",
            "https://bots.example.com ",
            "https://bots.example.com\r\nX: 1",
            "https://127.0.0.1",
            "https://192.168.0.10:8443",
            "https://2130706433",
            "https://0x7f000001",
            "https://0x7f.1",
            "https://[::1]",
            "https://localhost",
            "https://localhost:7777",
            "https://app.localhost",
            "null",
            "*",
        ] {
            assert!(hosting(bad).is_err(), "{bad:?} must be rejected");
        }
        let long = format!("https://{}.example.com", "a".repeat(64));
        assert!(hosting(&long).is_err());
    }

    #[test]
    fn a_refused_origin_says_what_is_wrong_with_it() {
        for (origin, expected) in [
            ("http://my-mac", "https"),
            ("https://bots.example.com:0", "port"),
            ("https://bots.example.com/app", "host"),
            ("https://192.168.0.10", "ip"),
            ("https://localhost", "localhost"),
        ] {
            match hosting(origin).unwrap_err() {
                TeamPolicyError::InvalidHosting { reason, .. } => {
                    assert_eq!(reason, expected, "{origin}")
                }
                other => panic!("{origin}: {other}"),
            }
        }
    }

    #[test]
    fn pasted_origins_are_tidied_but_not_trusted() {
        assert_eq!(
            normalize_public_origin("  HTTPS://Bots.Example.com:443/ "),
            "https://bots.example.com"
        );
        assert_eq!(
            normalize_public_origin("https://bots.example.com:8443"),
            "https://bots.example.com:8443"
        );
        assert!(hosting(&normalize_public_origin("https://bots.example.com/app/")).is_err());
    }

    #[test]
    fn a_phone_block_must_fit_its_address() {
        let good = PhoneAccess {
            host: "my-mac.example.ts.net".into(),
            https_port: 8443,
            local_port: 4789,
            made_here: true,
            only_me: true,
            owner: "0123456789abcdef0123456789abcdef".into(),
        };
        type Change = fn(&mut PhoneAccess);
        let check = |origin: Option<&str>, change: Change| {
            let mut phone = good.clone();
            change(&mut phone);
            validate_hosting_config(&HostingConfigFile {
                public_origin: origin.map(str::to_string),
                phone: Some(phone),
                ..HostingConfigFile::default()
            })
        };
        let origin = Some("https://my-mac.example.ts.net:8443");
        assert_eq!(check(origin, |_| {}), Ok(()));
        assert_eq!(check(origin, |p| p.owner.clear()), Ok(()));
        let bad: [(Option<&str>, Change); 10] = [
            (None, |_| {}),
            (Some("https://my-mac.example.ts.net"), |_| {}),
            (Some("https://bots.example.com:8443"), |_| {}),
            (origin, |p| p.host = "My-Mac.example.ts.net".into()),
            (Some("https://my-mac.example.ts.net:4443"), |p| {
                p.https_port = 4443
            }),
            (origin, |p| {
                p.host.push_str(":8443");
                p.https_port = 443;
            }),
            (origin, |p| p.local_port = 0),
            (origin, |p| p.owner = "owner@example.com".into()),
            (origin, |p| p.owner.push('0')),
            (origin, |p| p.owner.make_ascii_uppercase()),
        ];
        for (n, (origin, change)) in bad.into_iter().enumerate() {
            let refused = check(origin, change);
            assert!(
                matches!(
                    refused,
                    Err(TeamPolicyError::InvalidHosting { reason: "file", .. })
                ),
                "{n}: {refused:?}"
            );
        }
    }

    #[test]
    fn device_ttl_is_bounded() {
        for (days, ok) in [(0, false), (1, true), (90, true), (91, false)] {
            let cfg = HostingConfigFile {
                device_ttl_days: days,
                ..HostingConfigFile::default()
            };
            assert_eq!(validate_hosting_config(&cfg).is_ok(), ok, "{days}");
        }
    }
}
