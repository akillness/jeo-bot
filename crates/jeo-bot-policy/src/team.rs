//! Hosted team policy: validation for `team.json`, `hosting.json` and bot avatars, and the
//! gate that decides how a delegated item may run. No Rattle mirror exists for this module.

use crate::policy_gate::{assert_no_raw_bot_secrets, validate_bot_slug, PolicyGateError};
use jeo_bot_types::{
    parse_execution_mode, HostingConfigFile, TeamApproval, TeamConfigFile, TeamWorker,
    BOT_AVATAR_IDS, HOSTING_CONFIG_VERSION, MAX_DEVICE_TTL_DAYS, MAX_TEAM_INSTRUCTIONS_CHARS,
    MAX_TEAM_ITEMS, MAX_TEAM_ITEM_TIMEOUT_SECS, MAX_TEAM_PARALLEL, MAX_TEAM_PRIORITY,
    MAX_TEAM_RETRIES, MAX_TEAM_SKILL_CHARS, MAX_TEAM_WORKERS, MAX_TEAM_WORKER_HINT_CHARS,
    MAX_TEAM_WORKER_SKILLS, MAX_TEAM_WORKER_TITLE_CHARS, MIN_DEVICE_TTL_DAYS,
    MIN_TEAM_ITEM_TIMEOUT_SECS, TEAM_CONFIG_VERSION,
};
use std::fmt::Display;
use std::ops::RangeInclusive;
use thiserror::Error;

const MAX_HOST_LEN: usize = 253;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum TeamPolicyError {
    #[error("invalid team settings: {0}")]
    InvalidTeam(String),
    #[error("invalid hosting settings: {0}")]
    InvalidHosting(String),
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
    assert_no_raw_bot_secrets(&to_value(cfg).map_err(TeamPolicyError::InvalidHosting)?)?;
    check_hosting(cfg).map_err(TeamPolicyError::InvalidHosting)
}

fn check_hosting(cfg: &HostingConfigFile) -> Result<(), String> {
    check_version(cfg.version, HOSTING_CONFIG_VERSION)?;
    check_range(
        "device_ttl_days",
        cfg.device_ttl_days,
        MIN_DEVICE_TTL_DAYS..=MAX_DEVICE_TTL_DAYS,
    )?;
    match &cfg.public_origin {
        Some(origin) => check_public_origin(origin),
        None => Ok(()),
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
fn check_public_origin(origin: &str) -> Result<(), String> {
    const SHAPE: &str =
        "public_origin must look like https://bots.example.com or https://bots.example.com:8443";
    let Some(authority) = origin.strip_prefix("https://") else {
        return Err(format!("{SHAPE} (https is required)"));
    };
    if origin.bytes().any(|b| b.is_ascii_uppercase()) {
        return Err("public_origin must be lower-case".to_string());
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    if let Some(port) = port {
        let canonical = port.parse::<u16>().ok().filter(|p| *p > 0);
        if canonical.map(|p| p.to_string()).as_deref() != Some(port) {
            return Err(format!("{SHAPE} (port must be 1-65535)"));
        }
        if port == "443" {
            return Err("leave out ':443' in public_origin; browsers never send it".to_string());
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
        return Err(format!(
            "{SHAPE} (no path, user name, wildcard or special characters)"
        ));
    }
    let last = labels[labels.len() - 1];
    // Browsers read a host whose last label is a number as an IPv4 address.
    let numeric = last.bytes().all(|b| b.is_ascii_digit())
        || last
            .strip_prefix("0x")
            .is_some_and(|hex| hex.bytes().all(|b| b.is_ascii_hexdigit()));
    if numeric {
        return Err("public_origin must be a host name, not an IP address".to_string());
    }
    if last == "localhost" {
        return Err("public_origin must not be localhost".to_string());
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
    use jeo_bot_types::team_templates;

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
