#![forbid(unsafe_code)]

use chrono::Utc;
use jeo_bot_policy::{
    assert_no_raw_bot_secrets, clamp_fallback_hops, clamp_max_hops, clamp_max_turns,
    compute_stop_cutoff, decide_handoff, hex_encode, is_never_read_import_path, is_seq_fenced,
    redact_secrets, sha256_hex, should_trip_circuit_breaker, validate_bot_name, validate_bot_slug,
    validate_channel_id, validate_channel_name, validate_env_var_name, validate_router_config,
    validate_workspace_path, ChannelPolicyError, HandoffDecision, PolicyGateError,
    RouterPolicyError, SKILL_TOON_MAX_BYTES,
};
use jeo_bot_types::{
    AuditEvent, BotConfig, ChannelConfig, ChannelKind, DeliveryMode, HandoffStatus, MemoryEntry,
    RoomHandoff, RoomMessage, RoomState, RouterAuditRow, RouterConfig, RouterHealthRow,
    ScheduleKind, ScheduleRule, ScheduleRun,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use thiserror::Error;

pub const BOT_MEMORY_LINE_CAP: usize = 200;
pub const BOT_READD_GUARD_MS: i64 = 14 * 24 * 60 * 60 * 1000;
pub const SCHEMA_VERSION: i64 = 3;
pub const CHANNEL_EVENTS_MAX_PER_CHANNEL: usize = 5000;
pub const ROUTER_AUDIT_MAX_ROWS: usize = 2000;
pub const MAX_SKILL_FILE_BYTES: u64 = 64 * 1024;
pub const MAX_EXTERNAL_SKILLS_SCAN: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkillFormat {
    Toon,
    Markdown,
}

impl SkillFormat {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Toon => "toon",
            Self::Markdown => "markdown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDocument {
    pub name: String,
    pub format: SkillFormat,
    pub content: String,
    pub full_chars: usize,
    pub full_token_weight: usize,
    pub external: bool,
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("policy error: {0}")]
    Policy(#[from] PolicyGateError),
    #[error("channel policy error: {0}")]
    ChannelPolicy(#[from] ChannelPolicyError),
    #[error("router policy error: {0}")]
    RouterPolicy(#[from] RouterPolicyError),
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("bot not found: {0}")]
    BotNotFound(String),
    #[error("bot already exists: {0}")]
    BotExists(String),
    #[error("cannot remove bot '{slug}': still referenced by channel(s): {}", channels.join(", "))]
    BotReferencedByChannels { slug: String, channels: Vec<String> },
    #[error("channel not found: {0}")]
    ChannelNotFound(String),
    #[error("channel already exists: {0}")]
    ChannelExists(String),
    #[error("room not found: {0}")]
    RoomNotFound(String),
    #[error("rule not found: {0}")]
    RuleNotFound(String),
    #[error("invalid argument: {0}")]
    InvalidArg(String),
    #[error("memory entry was recently forgotten (14-day guard): {0}")]
    MemoryForgotten(String),
    #[error("schema version {0} is newer than supported {SCHEMA_VERSION}")]
    UnsupportedSchemaVersion(i64),
    #[error("random generation failed: {0}")]
    Random(String),
}

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

pub fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

pub fn random_hex(bytes: usize) -> Result<String, StoreError> {
    let mut buf = vec![0u8; bytes];
    getrandom::getrandom(&mut buf).map_err(|e| StoreError::Random(e.to_string()))?;
    Ok(hex_encode(&buf))
}

pub fn ensure_private_dir(path: &Path) -> Result<(), StoreError> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

pub fn write_private_file(path: &Path, content: &[u8]) -> Result<(), StoreError> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", random_hex(6)?));
    let write_res: Result<(), std::io::Error> = (|| {
        use std::io::Write;
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut file = opts.open(&tmp)?;
        file.write_all(content)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[derive(Debug, Clone)]
pub struct BotHome {
    pub root: PathBuf,
}

impl BotHome {
    pub fn resolve_default() -> PathBuf {
        if let Ok(v) = std::env::var("JEO_BOT_HOME") {
            if !v.trim().is_empty() {
                return PathBuf::from(v);
            }
        }
        if let Ok(v) = std::env::var("JEO_BOTS_HOME") {
            if !v.trim().is_empty() {
                return PathBuf::from(v);
            }
        }
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join(".jeo-bot")
    }

    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn bots_dir(&self) -> PathBuf {
        self.root.join("bots")
    }

    pub fn bot_dir(&self, slug: &str) -> PathBuf {
        self.bots_dir().join(slug)
    }

    pub fn db_path(&self) -> PathBuf {
        self.root.join("state.db")
    }

    pub fn token_path(&self) -> PathBuf {
        self.root.join("daemon.token")
    }

    pub fn router_config_path(&self) -> PathBuf {
        self.root.join("router.json")
    }

    pub fn load_router_config(&self) -> Result<Option<RouterConfig>, StoreError> {
        let path = self.router_config_path();
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(StoreError::InvalidArg(
                "router.json must be a regular file".to_string(),
            ));
        }
        let raw = fs::read_to_string(&path)?;
        let value: serde_json::Value = serde_json::from_str(&raw)?;
        assert_no_raw_bot_secrets(&value)?;
        let cfg: RouterConfig = serde_json::from_value(value)?;
        validate_router_config(&cfg)?;
        Ok(Some(cfg))
    }

    pub fn save_router_config(&self, cfg: &RouterConfig) -> Result<RouterConfig, StoreError> {
        let mut normalized = cfg.clone();
        normalized.max_fallback_hops = clamp_fallback_hops(normalized.max_fallback_hops);
        normalized.updated_at = now_iso();
        validate_router_config(&normalized)?;
        let value = serde_json::to_value(&normalized)?;
        assert_no_raw_bot_secrets(&value)?;
        let serialized = serde_json::to_vec_pretty(&normalized)?;
        write_private_file(&self.router_config_path(), &serialized)?;
        if let Ok(db) = self.open_db() {
            let _ = db.append_audit_event(
                "router",
                "save_config",
                None,
                None,
                json!({
                    "strategy": normalized.strategy.as_str(),
                    "default_profile": normalized.default_profile.as_str(),
                    "route_count": normalized.routes.len(),
                }),
            );
        }
        Ok(normalized)
    }

    pub fn init(&self) -> Result<(), StoreError> {
        ensure_private_dir(&self.root)?;
        ensure_private_dir(&self.bots_dir())?;
        let _ = self.open_db()?;
        Ok(())
    }

    pub fn open_db(&self) -> Result<StateDb, StoreError> {
        ensure_private_dir(&self.root)?;
        let db_path = self.db_path();
        let db = StateDb::open(&db_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&db_path, fs::Permissions::from_mode(0o600));
        }
        Ok(db)
    }

    pub fn forbidden_roots(&self) -> Vec<PathBuf> {
        let mut roots = vec![self.root.clone(), self.bots_dir()];
        if let Ok(cfg) = std::env::var("JEO_CONFIG_DIR") {
            if !cfg.trim().is_empty() {
                roots.push(PathBuf::from(cfg));
            }
        }
        if let Ok(cc_dir) = std::env::var("CLAUDE_CONFIG_DIR") {
            if !cc_dir.trim().is_empty() {
                roots.push(PathBuf::from(cc_dir));
            }
        }
        if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
            let h = PathBuf::from(home);
            for rel in [
                ".jeo", ".claude", ".ssh", ".aws", ".gnupg", ".kube", ".docker",
            ] {
                roots.push(h.join(rel));
            }
        }
        roots
    }

    pub fn create_bot(&self, config: &BotConfig, soul: &str) -> Result<BotConfig, StoreError> {
        validate_bot_slug(&config.slug)?;
        validate_bot_name(&config.name)?;
        let forbidden = self.forbidden_roots();
        let forbidden_refs: Vec<&Path> = forbidden.iter().map(PathBuf::as_path).collect();
        let canonical_ws = validate_workspace_path(Path::new(&config.workspace), &forbidden_refs)?;

        let mut normalized = config.clone();
        normalized.workspace = canonical_ws.to_string_lossy().to_string();
        if let Some(dirs) = &normalized.skills_dirs {
            let mut validated = Vec::with_capacity(dirs.len());
            for d in dirs {
                let canon = validate_external_skills_dir(Path::new(d), &forbidden_refs)?;
                validated.push(canon.to_string_lossy().to_string());
            }
            normalized.skills_dirs = Some(validated);
        }
        let json_val = serde_json::to_value(&normalized)?;
        assert_no_raw_bot_secrets(&json_val)?;

        ensure_private_dir(&self.bots_dir())?;
        let dir = self.bot_dir(&normalized.slug);
        if dir.exists() {
            return Err(StoreError::BotExists(normalized.slug));
        }
        ensure_private_dir(&dir)?;
        ensure_private_dir(&dir.join("memory"))?;
        ensure_private_dir(&dir.join("skills"))?;

        let serialized = serde_json::to_vec_pretty(&normalized)?;
        write_private_file(&dir.join("bot.json"), &serialized)?;
        write_private_file(&dir.join("SOUL.md"), soul.as_bytes())?;
        write_private_file(&dir.join("MEMORY.md"), b"")?;

        let db = self.open_db()?;
        let _ = db.append_audit_event(
            "bot",
            "create",
            Some(&normalized.slug),
            None,
            json!({ "access_mode": normalized.access_mode.as_str(), "workspace": normalized.workspace }),
        );
        Ok(normalized)
    }

    pub fn load_bot(&self, slug: &str) -> Result<BotConfig, StoreError> {
        validate_bot_slug(slug)?;
        let dir = self.bot_dir(slug);
        if dir.exists() && fs::symlink_metadata(&dir)?.file_type().is_symlink() {
            return Err(StoreError::InvalidArg(format!(
                "bot directory '{slug}' must not be a symlink"
            )));
        }
        let path = dir.join("bot.json");
        if !path.exists() {
            return Err(StoreError::BotNotFound(slug.to_string()));
        }
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(StoreError::InvalidArg(format!(
                "bot.json for '{slug}' must be a regular file"
            )));
        }
        let raw = fs::read_to_string(&path)?;
        let value: serde_json::Value = serde_json::from_str(&raw)?;
        assert_no_raw_bot_secrets(&value)?;
        let cfg: BotConfig = serde_json::from_value(value)?;
        validate_bot_slug(&cfg.slug)?;
        if cfg.slug != slug {
            return Err(StoreError::InvalidArg(format!(
                "bot.json slug '{}' does not match directory '{slug}'",
                cfg.slug
            )));
        }
        Ok(cfg)
    }

    pub fn save_bot(&self, config: &BotConfig) -> Result<BotConfig, StoreError> {
        validate_bot_slug(&config.slug)?;
        validate_bot_name(&config.name)?;
        let dir = self.bot_dir(&config.slug);
        if !dir.exists() {
            return Err(StoreError::BotNotFound(config.slug.clone()));
        }
        let dir_meta = fs::symlink_metadata(&dir)?;
        if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
            return Err(StoreError::InvalidArg(format!(
                "bot directory '{}' must not be a symlink",
                config.slug
            )));
        }
        let forbidden = self.forbidden_roots();
        let forbidden_refs: Vec<&Path> = forbidden.iter().map(PathBuf::as_path).collect();
        let canonical_ws = validate_workspace_path(Path::new(&config.workspace), &forbidden_refs)?;
        let mut updated = config.clone();
        updated.workspace = canonical_ws.to_string_lossy().to_string();
        if let Some(dirs) = &updated.skills_dirs {
            let mut validated = Vec::with_capacity(dirs.len());
            for d in dirs {
                let canon = validate_external_skills_dir(Path::new(d), &forbidden_refs)?;
                validated.push(canon.to_string_lossy().to_string());
            }
            updated.skills_dirs = Some(validated);
        }
        updated.updated_at = now_iso();
        let value = serde_json::to_value(&updated)?;
        assert_no_raw_bot_secrets(&value)?;
        write_private_file(&dir.join("bot.json"), &serde_json::to_vec_pretty(&updated)?)?;
        Ok(updated)
    }

    pub fn list_bots(&self) -> Result<Vec<BotConfig>, StoreError> {
        let bots_dir = self.bots_dir();
        if !bots_dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut bots = Vec::new();
        for entry in fs::read_dir(&bots_dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let slug = entry.file_name().to_string_lossy().to_string();
            if validate_bot_slug(&slug).is_err() {
                continue;
            }
            if let Ok(bot) = self.load_bot(&slug) {
                bots.push(bot);
            }
        }
        bots.sort_by(|a, b| a.slug.cmp(&b.slug));
        Ok(bots)
    }

    pub fn remove_bot(&self, slug: &str) -> Result<(), StoreError> {
        validate_bot_slug(slug)?;
        let dir = self.bot_dir(slug);
        if !dir.exists() {
            return Err(StoreError::BotNotFound(slug.to_string()));
        }
        let meta = fs::symlink_metadata(&dir)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
            return Err(StoreError::InvalidArg(
                "refusing to remove symlink or non-directory bot entry".to_string(),
            ));
        }
        let canon_bots = fs::canonicalize(self.bots_dir())?;
        let canon_target = fs::canonicalize(&dir)?;
        if !canon_target.starts_with(&canon_bots) || canon_target == canon_bots {
            return Err(StoreError::InvalidArg(
                "refusing to remove path outside bots directory".to_string(),
            ));
        }
        let db = self.open_db()?;
        let channels = db.list_channels_for_bot(slug)?;
        if !channels.is_empty() {
            return Err(StoreError::BotReferencedByChannels {
                slug: slug.to_string(),
                channels,
            });
        }
        fs::remove_dir_all(&canon_target)?;
        db.purge_bot_data(slug)?;
        let _ = db.append_audit_event("bot", "remove", Some(slug), None, json!({}));
        Ok(())
    }

    pub fn read_soul(&self, slug: &str) -> Result<String, StoreError> {
        validate_bot_slug(slug)?;
        let path = self.bot_dir(slug).join("SOUL.md");
        if !path.exists() {
            return Ok(String::new());
        }
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(StoreError::InvalidArg(
                "SOUL.md must be a regular file".to_string(),
            ));
        }
        Ok(fs::read_to_string(path)?)
    }

    pub fn read_memory_md_lines(&self, slug: &str) -> Result<Vec<String>, StoreError> {
        validate_bot_slug(slug)?;
        let path = self.bot_dir(slug).join("MEMORY.md");
        if !path.exists() {
            return Ok(Vec::new());
        }
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(StoreError::InvalidArg(
                "MEMORY.md must be a regular file".to_string(),
            ));
        }
        let raw = fs::read_to_string(path)?;
        Ok(raw
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_string)
            .collect())
    }

    pub fn write_memory_md_lines(&self, slug: &str, lines: &[String]) -> Result<(), StoreError> {
        validate_bot_slug(slug)?;
        let dir = self.bot_dir(slug);
        if !dir.exists() {
            return Err(StoreError::BotNotFound(slug.to_string()));
        }
        let dir_meta = fs::symlink_metadata(&dir)?;
        if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
            return Err(StoreError::InvalidArg(format!(
                "bot directory '{slug}' must not be a symlink"
            )));
        }
        let mem_path = dir.join("MEMORY.md");
        if mem_path.exists() {
            let meta = fs::symlink_metadata(&mem_path)?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(StoreError::InvalidArg(
                    "MEMORY.md must be a regular file".to_string(),
                ));
            }
        }
        let body = if lines.is_empty() {
            String::new()
        } else {
            format!("{}\n", lines.join("\n"))
        };
        write_private_file(&mem_path, body.as_bytes())
    }

    pub fn read_memory_md(&self, slug: &str) -> Result<String, StoreError> {
        let lines = self.read_memory_md_lines(slug)?;
        let start = lines.len().saturating_sub(BOT_MEMORY_LINE_CAP);
        Ok(lines[start..].join("\n"))
    }

    pub fn append_memory_md_line(
        &self,
        slug: &str,
        source: &str,
        content: &str,
    ) -> Result<(), StoreError> {
        validate_bot_slug(slug)?;
        let dir = self.bot_dir(slug);
        if !dir.exists() {
            return Err(StoreError::BotNotFound(slug.to_string()));
        }
        let dir_meta = fs::symlink_metadata(&dir)?;
        if dir_meta.file_type().is_symlink() || !dir_meta.file_type().is_dir() {
            return Err(StoreError::InvalidArg(format!(
                "bot directory '{slug}' must not be a symlink"
            )));
        }
        let mem_path = dir.join("MEMORY.md");
        let existing = if mem_path.exists() {
            let meta = fs::symlink_metadata(&mem_path)?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(StoreError::InvalidArg(
                    "MEMORY.md must be a regular file".to_string(),
                ));
            }
            fs::read_to_string(&mem_path)?
        } else {
            String::new()
        };
        let clean_source: String = source
            .chars()
            .filter(|c| !matches!(c, '\n' | '\r' | ']' | '['))
            .collect();
        let clean = content.split_whitespace().collect::<Vec<_>>().join(" ");
        let date = Utc::now().format("%Y-%m-%d");
        let line = format!("- [{date} src={clean_source}] {clean}");
        let mut lines: Vec<String> = existing
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_string)
            .collect();
        lines.push(line);
        if lines.len() > BOT_MEMORY_LINE_CAP {
            let drain = lines.len() - BOT_MEMORY_LINE_CAP;
            lines.drain(0..drain);
        }
        let body = format!("{}\n", lines.join("\n"));
        write_private_file(&mem_path, body.as_bytes())
    }

    pub fn record_forgotten_tombstone(&self, slug: &str, key: &str) -> Result<(), StoreError> {
        validate_bot_slug(slug)?;
        let path = self.bot_dir(slug).join("memory").join(".forgotten.json");
        let existing: BTreeMap<String, i64> = if path.exists() {
            let meta = fs::symlink_metadata(&path)?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(StoreError::InvalidArg(
                    ".forgotten.json must be a regular file".to_string(),
                ));
            }
            serde_json::from_str(&fs::read_to_string(&path)?)?
        } else {
            BTreeMap::new()
        };
        let now = now_ms();
        let mut migrated = BTreeMap::new();
        for (k, ts) in existing {
            if now - ts >= BOT_READD_GUARD_MS {
                continue;
            }
            let hashed = if k.starts_with("sha256:") {
                k
            } else {
                tombstone_hash_key(&k)
            };
            let entry = migrated.entry(hashed).or_insert(ts);
            if ts > *entry {
                *entry = ts;
            }
        }
        migrated.insert(tombstone_hash_key(key), now);
        write_private_file(&path, &serde_json::to_vec_pretty(&migrated)?)
    }

    pub fn is_recently_forgotten(&self, slug: &str, key: &str) -> Result<bool, StoreError> {
        validate_bot_slug(slug)?;
        let path = self.bot_dir(slug).join("memory").join(".forgotten.json");
        let meta = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(StoreError::InvalidArg(
                ".forgotten.json must be a regular file".to_string(),
            ));
        }
        let raw = fs::read_to_string(&path)?;
        let map: BTreeMap<String, i64> = serde_json::from_str(&raw)?;
        let now = now_ms();
        let hashed = tombstone_hash_key(key);
        Ok(map
            .get(&hashed)
            .or_else(|| map.get(key))
            .is_some_and(|ts| now - *ts < BOT_READD_GUARD_MS))
    }

    /// Atomically remove all lines matching `normalized_key` from both Core `MEMORY.md`
    /// and Archival `memory/archive.md`, returning total removed lines.
    pub fn remove_memory_lines_matching(
        &self,
        slug: &str,
        normalized_key: &str,
    ) -> Result<usize, StoreError> {
        validate_bot_slug(slug)?;
        if normalized_key.is_empty() {
            return Ok(0);
        }
        let mut removed = 0usize;

        let core_path = self.bot_dir(slug).join("MEMORY.md");
        if core_path.exists() {
            let core_lines = self.read_memory_md_lines(slug)?;
            let before = core_lines.len();
            let kept: Vec<String> = core_lines
                .into_iter()
                .filter(|line| normalize_memory_fact(line) != normalized_key)
                .collect();
            let diff = before - kept.len();
            if diff > 0 {
                self.write_memory_md_lines(slug, &kept)?;
                removed += diff;
            }
        }

        let archive_path = self.bot_dir(slug).join("memory").join("archive.md");
        if archive_path.exists() {
            let meta = fs::symlink_metadata(&archive_path)?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(StoreError::InvalidArg(
                    "memory/archive.md must be a regular file".to_string(),
                ));
            }
            let raw = fs::read_to_string(&archive_path)?;
            let archive_lines: Vec<String> = raw
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(str::to_string)
                .collect();
            let before = archive_lines.len();
            let kept: Vec<String> = archive_lines
                .into_iter()
                .filter(|line| normalize_memory_fact(line) != normalized_key)
                .collect();
            let diff = before - kept.len();
            if diff > 0 {
                let body = if kept.is_empty() {
                    String::new()
                } else {
                    format!("{}\n", kept.join("\n"))
                };
                write_private_file(&archive_path, body.as_bytes())?;
                removed += diff;
            }
        }

        Ok(removed)
    }

    pub fn count_active_tombstones(&self, slug: &str) -> Result<usize, StoreError> {
        validate_bot_slug(slug)?;
        let path = self.bot_dir(slug).join("memory").join(".forgotten.json");
        if !path.exists() {
            return Ok(0);
        }
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(StoreError::InvalidArg(
                ".forgotten.json must be a regular file".to_string(),
            ));
        }
        let raw = fs::read_to_string(&path)?;
        let map: BTreeMap<String, i64> = serde_json::from_str(&raw)?;
        let now = now_ms();
        Ok(map
            .values()
            .filter(|ts| now - **ts < BOT_READD_GUARD_MS)
            .count())
    }

    pub fn list_archival_files(&self, slug: &str) -> Result<(Vec<String>, usize, u64), StoreError> {
        validate_bot_slug(slug)?;
        let mem_dir = self.bot_dir(slug).join("memory");
        if !mem_dir.is_dir() {
            return Ok((Vec::new(), 0, 0));
        }
        let mut files = Vec::new();
        let mut total_lines = 0usize;
        let mut total_bytes = 0u64;
        for entry in fs::read_dir(&mem_dir)? {
            let entry = entry?;
            let path = entry.path();
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                continue;
            }
            if path.extension().is_some_and(|e| e == "md") {
                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                    files.push(name.to_string());
                    total_bytes = total_bytes.saturating_add(meta.len());
                    if let Ok(raw) = fs::read_to_string(&path) {
                        total_lines += raw.lines().filter(|l| !l.trim().is_empty()).count();
                    }
                }
            }
        }
        files.sort();
        Ok((files, total_lines, total_bytes))
    }

    pub fn append_archive_lines(
        &self,
        slug: &str,
        lines: &[String],
    ) -> Result<PathBuf, StoreError> {
        validate_bot_slug(slug)?;
        let mem_dir = self.bot_dir(slug).join("memory");
        ensure_private_dir(&mem_dir)?;
        let archive_path = mem_dir.join("archive.md");
        let mut existing: Vec<String> = if archive_path.exists() {
            let meta = fs::symlink_metadata(&archive_path)?;
            if meta.file_type().is_symlink() || !meta.file_type().is_file() {
                return Err(StoreError::InvalidArg(
                    "memory/archive.md must be a regular file".to_string(),
                ));
            }
            fs::read_to_string(&archive_path)?
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(str::to_string)
                .collect()
        } else {
            Vec::new()
        };
        let mut seen: std::collections::BTreeSet<String> = existing.iter().cloned().collect();
        for line in lines {
            let trimmed = line.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                existing.push(trimmed.to_string());
            }
        }
        let body = if existing.is_empty() {
            String::new()
        } else {
            format!("{}\n", existing.join("\n"))
        };
        write_private_file(&archive_path, body.as_bytes())?;
        Ok(archive_path)
    }

    pub fn list_skill_documents(
        &self,
        slug: &str,
        extra_dirs: &[PathBuf],
    ) -> Result<Vec<SkillDocument>, StoreError> {
        validate_bot_slug(slug)?;
        let mut by_name: BTreeMap<String, SkillDocument> = BTreeMap::new();
        let forbidden = self.forbidden_roots();
        let forbidden_refs: Vec<&Path> = forbidden.iter().map(PathBuf::as_path).collect();

        // 1. Scan optional external directories first (read-only, lower precedence than local bot skills)
        for dir in extra_dirs {
            let canonical = match validate_external_skills_dir(dir, &forbidden_refs) {
                Ok(c) => c,
                Err(err) => {
                    eprintln!("warning: skipping skills dir '{}': {err}", dir.display());
                    continue;
                }
            };
            let docs = scan_skills_dir(&canonical, true, MAX_EXTERNAL_SKILLS_SCAN);
            for doc in docs {
                by_name.entry(doc.name.clone()).or_insert(doc);
            }
        }

        // 2. Scan bot-local skills directory (highest precedence)
        let local_dir = self.bot_dir(slug).join("skills");
        if local_dir.is_dir() {
            let local_is_symlink = fs::symlink_metadata(&local_dir)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(true);
            if !local_is_symlink {
                for doc in scan_skills_dir(&local_dir, false, MAX_EXTERNAL_SKILLS_SCAN) {
                    by_name.insert(doc.name.clone(), doc);
                }
            }
        }

        Ok(by_name.into_values().collect())
    }

    pub fn list_skill_files(&self, slug: &str) -> Result<Vec<(String, String)>, StoreError> {
        Ok(self
            .list_skill_documents(slug, &[])?
            .into_iter()
            .map(|d| (d.name, d.content))
            .collect())
    }
}

pub fn validate_external_skills_dir(
    dir: &Path,
    forbidden_roots: &[&Path],
) -> Result<PathBuf, StoreError> {
    let raw = dir.to_string_lossy();
    if raw.trim().is_empty() || raw.contains(['\0', '\r', '\n']) {
        return Err(StoreError::InvalidArg(
            "skills directory path is empty or contains control characters".to_string(),
        ));
    }
    let meta = fs::symlink_metadata(dir).map_err(|e| {
        StoreError::InvalidArg(format!("cannot inspect skills directory '{}': {e}", raw))
    })?;
    if meta.file_type().is_symlink() || !meta.file_type().is_dir() {
        return Err(StoreError::InvalidArg(format!(
            "skills directory '{}' must be a regular directory (symlinks forbidden)",
            raw
        )));
    }
    let canonical = fs::canonicalize(dir).map_err(|e| {
        StoreError::InvalidArg(format!(
            "cannot canonicalize skills directory '{}': {e}",
            raw
        ))
    })?;
    if is_never_read_import_path(&canonical) {
        return Err(StoreError::InvalidArg(format!(
            "skills directory '{}' overlaps protected path component",
            canonical.display()
        )));
    }
    for root in forbidden_roots {
        let target_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        if target_root.is_absolute()
            && (canonical.starts_with(&target_root) || target_root.starts_with(&canonical))
        {
            return Err(StoreError::InvalidArg(format!(
                "skills directory '{}' overlaps protected root '{}'",
                canonical.display(),
                target_root.display()
            )));
        }
    }
    Ok(canonical)
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn text_token_weight(s: &str) -> usize {
    s.chars()
        .map(|c| if c.is_ascii() { 1usize } else { 2usize })
        .sum()
}

fn read_regular_bounded_string(path: &Path, max_bytes: u64) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() || meta.len() > max_bytes {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn file_regular_size(path: &Path) -> Option<u64> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return None;
    }
    Some(meta.len())
}

fn scan_skills_dir(dir: &Path, external: bool, max_skills: usize) -> Vec<SkillDocument> {
    let mut out: BTreeMap<String, SkillDocument> = BTreeMap::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    names.sort();

    for path in names {
        if out.len() >= max_skills {
            break;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.file_type().is_dir() {
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            if jeo_bot_policy::NEVER_READ_FOLDERS.contains(&name.to_ascii_lowercase().as_str()) {
                continue;
            }
            let toon_path = path.join("SKILL.toon");
            let md_path = path.join("SKILL.md");
            let md_raw = read_regular_bounded_string(&md_path, MAX_SKILL_FILE_BYTES);
            let md_fallback_bytes = file_regular_size(&md_path)
                .map(|b| b.min(256 * 1024) as usize)
                .unwrap_or(0);
            if let Some(toon_raw) = read_regular_bounded_string(&toon_path, MAX_SKILL_FILE_BYTES) {
                let scrubbed = if external {
                    redact_secrets(&toon_raw).text
                } else {
                    toon_raw
                };
                let content = truncate_utf8_bytes(&scrubbed, SKILL_TOON_MAX_BYTES as usize);
                let toon_weight = text_token_weight(&content);
                let (full_chars, full_token_weight) = if let Some(m) = md_raw.as_deref() {
                    (
                        m.chars().count().max(content.chars().count()),
                        text_token_weight(m).max(toon_weight),
                    )
                } else {
                    (
                        md_fallback_bytes.max(content.chars().count()),
                        md_fallback_bytes.max(toon_weight),
                    )
                };
                out.insert(
                    name.to_string(),
                    SkillDocument {
                        name: name.to_string(),
                        format: SkillFormat::Toon,
                        content,
                        full_chars,
                        full_token_weight,
                        external,
                    },
                );
            } else if let Some(raw) = md_raw {
                let content = if external {
                    redact_secrets(&raw).text
                } else {
                    raw
                };
                let full_chars = content.chars().count();
                let full_token_weight = text_token_weight(&content);
                out.insert(
                    name.to_string(),
                    SkillDocument {
                        name: name.to_string(),
                        format: SkillFormat::Markdown,
                        content,
                        full_chars,
                        full_token_weight,
                        external,
                    },
                );
            }
        } else if meta.file_type().is_file() {
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if ext != "toon" && ext != "md" {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if stem.starts_with('.') {
                continue;
            }
            let Some(raw) = read_regular_bounded_string(&path, MAX_SKILL_FILE_BYTES) else {
                continue;
            };
            let scrubbed = if external {
                redact_secrets(&raw).text
            } else {
                raw
            };
            if ext == "toon" {
                let content = truncate_utf8_bytes(&scrubbed, SKILL_TOON_MAX_BYTES as usize);
                let prev = out.get(stem).filter(|d| d.format == SkillFormat::Markdown);
                let full_chars = prev
                    .map(|d| d.full_chars)
                    .unwrap_or(0)
                    .max(content.chars().count());
                let full_token_weight = prev
                    .map(|d| d.full_token_weight)
                    .unwrap_or(0)
                    .max(text_token_weight(&content));
                out.insert(
                    stem.to_string(),
                    SkillDocument {
                        name: stem.to_string(),
                        format: SkillFormat::Toon,
                        content,
                        full_chars,
                        full_token_weight,
                        external,
                    },
                );
            } else if let Some(existing) = out.get_mut(stem) {
                if existing.format == SkillFormat::Toon {
                    existing.full_chars = existing.full_chars.max(scrubbed.chars().count());
                    existing.full_token_weight =
                        existing.full_token_weight.max(text_token_weight(&scrubbed));
                }
            } else {
                let full_chars = scrubbed.chars().count();
                let full_token_weight = text_token_weight(&scrubbed);
                out.insert(
                    stem.to_string(),
                    SkillDocument {
                        name: stem.to_string(),
                        format: SkillFormat::Markdown,
                        content: scrubbed,
                        full_chars,
                        full_token_weight,
                        external,
                    },
                );
            }
        }
    }
    out.into_values().collect()
}

pub fn normalize_memory_fact(content: &str) -> String {
    let mut s = content.trim();
    if let Some(rest) = s.strip_prefix("- ") {
        s = rest.trim();
    }
    if s.starts_with('[') {
        if let Some(end) = s.find(']') {
            s = s[end + 1..].trim();
        }
    }
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

pub fn strip_ko_particle(token: &str) -> &str {
    const PARTICLES: &[&str] = &[
        "으로", "에서", "에게", "은", "는", "이", "가", "을", "를", "에", "의", "로", "도", "만",
        "과", "와",
    ];
    for p in PARTICLES {
        if let Some(stem) = token.strip_suffix(p) {
            if stem.chars().count() >= 2 {
                return stem;
            }
        }
    }
    token
}

pub fn sanitize_fts_query(query: &str) -> String {
    let terms: Vec<String> = query
        .split_whitespace()
        .map(|raw| {
            let cleaned: String = raw
                .chars()
                .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            strip_ko_particle(&cleaned).to_string()
        })
        .filter(|t| !t.is_empty())
        .map(|t| format!("\"{t}\"*"))
        .collect();
    terms.join(" ")
}

const RECALL_STOPWORDS: &[&str] = &[
    "the",
    "and",
    "for",
    "with",
    "this",
    "that",
    "from",
    "have",
    "what",
    "when",
    "where",
    "which",
    "who",
    "how",
    "why",
    "are",
    "was",
    "were",
    "can",
    "could",
    "would",
    "should",
    "will",
    "just",
    "please",
    "about",
    "into",
    "over",
    "after",
    "your",
    "our",
    "you",
    "hello",
    "hey",
    "thanks",
    "thank",
    "hi",
    "ok",
    "okay",
    "yes",
    "no",
    "안녕",
    "하세요",
    "감사",
    "고마워",
    "오늘",
    "지금",
    "해주세요",
    "해줘",
    "알려줘",
    "뭐야",
    "in",
    "to",
    "on",
    "at",
    "is",
    "it",
    "of",
    "an",
    "as",
    "or",
    "by",
    "up",
    "so",
    "we",
    "me",
    "my",
    "do",
    "be",
    "if",
    "go",
];

pub fn sanitize_fts_recall_query(query: &str) -> String {
    let mut seen = std::collections::BTreeSet::new();
    let mut terms = Vec::new();
    for raw in query.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-') {
        let lower_raw = raw.to_ascii_lowercase();
        let lower = strip_ko_particle(&lower_raw).to_string();
        if lower.chars().count() < 2 {
            continue;
        }
        if RECALL_STOPWORDS.contains(&lower.as_str())
            || RECALL_STOPWORDS.contains(&lower_raw.as_str())
        {
            continue;
        }
        if seen.insert(lower.clone()) {
            terms.push(format!("\"{lower}\"*"));
        }
        if terms.len() >= 12 {
            break;
        }
    }
    terms.join(" OR ")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReserveHandoffResult {
    pub handoff: RoomHandoff,
    pub decision: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StopRoomResult {
    pub room_id: String,
    pub stopped_through_seq: u64,
    pub cancelled_handoffs: usize,
}

pub struct StateDb {
    conn: Connection,
}

impl StateDb {
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let conn = Connection::open(path)?;
        // busy_timeout MUST precede journal_mode = WAL
        conn.execute_batch("PRAGMA busy_timeout = 10000;")?;
        let current_mode: String = conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
            .unwrap_or_default();
        if !current_mode.eq_ignore_ascii_case("wal") {
            let mut last_err = None;
            let mut switched = false;
            for attempt in 0..10u64 {
                match conn.execute_batch("PRAGMA journal_mode = WAL;") {
                    Ok(()) => {
                        switched = true;
                        break;
                    }
                    Err(e) if is_sqlite_busy(&e) && attempt < 9 => {
                        last_err = Some(e);
                        std::thread::sleep(std::time::Duration::from_millis(25 * (attempt + 1)));
                    }
                    Err(e) => return Err(e.into()),
                }
            }
            if !switched {
                if let Some(e) = last_err {
                    return Err(e.into());
                }
            }
        }
        conn.execute_batch(
            "PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA secure_delete = ON;",
        )?;
        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(
            "PRAGMA busy_timeout = 10000;
             PRAGMA foreign_keys = ON;
             PRAGMA secure_delete = ON;",
        )?;
        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    pub fn journal_mode(&self) -> Result<String, StoreError> {
        Ok(self
            .conn
            .query_row("PRAGMA journal_mode;", [], |r| r.get::<_, String>(0))?)
    }

    fn migrate(&self) -> Result<(), StoreError> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version;", [], |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(StoreError::UnsupportedSchemaVersion(version));
        }
        if version < 1 {
            self.with_savepoint("sp_migrate_v1", |conn| {
                let inner_ver: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
                if inner_ver >= 1 {
                    return Ok(());
                }
                conn.execute_batch(
                    "CREATE TABLE IF NOT EXISTS bot_rooms (
                        id TEXT PRIMARY KEY,
                        name TEXT NOT NULL,
                        stopped_through_seq INTEGER NOT NULL DEFAULT 0,
                        max_hops INTEGER NOT NULL DEFAULT 4,
                        max_turns INTEGER NOT NULL DEFAULT 12,
                        created_at TEXT NOT NULL
                    );
                    CREATE TABLE IF NOT EXISTS bot_room_members (
                        room_id TEXT NOT NULL,
                        slug TEXT NOT NULL,
                        stopped_through_seq INTEGER NOT NULL DEFAULT 0,
                        joined_at TEXT NOT NULL,
                        PRIMARY KEY (room_id, slug),
                        FOREIGN KEY (room_id) REFERENCES bot_rooms(id) ON DELETE CASCADE
                    );
                    CREATE TABLE IF NOT EXISTS bot_room_messages (
                        sequence INTEGER PRIMARY KEY AUTOINCREMENT,
                        room_id TEXT NOT NULL,
                        sender TEXT NOT NULL,
                        text TEXT NOT NULL,
                        root_human_seq INTEGER,
                        hop INTEGER NOT NULL DEFAULT 0,
                        created_at TEXT NOT NULL,
                        FOREIGN KEY (room_id) REFERENCES bot_rooms(id) ON DELETE CASCADE
                    );
                    CREATE INDEX IF NOT EXISTS idx_bot_room_messages_room
                        ON bot_room_messages(room_id, sequence ASC);
                    CREATE TABLE IF NOT EXISTS bot_room_handoffs (
                        id TEXT PRIMARY KEY,
                        room_id TEXT NOT NULL,
                        source_seq INTEGER NOT NULL,
                        to_bot TEXT NOT NULL,
                        root_human_seq INTEGER NOT NULL,
                        hop INTEGER NOT NULL,
                        status TEXT NOT NULL,
                        reply_seq INTEGER,
                        error TEXT,
                        created_at TEXT NOT NULL,
                        updated_at TEXT NOT NULL,
                        UNIQUE (room_id, source_seq, to_bot),
                        FOREIGN KEY (room_id) REFERENCES bot_rooms(id) ON DELETE CASCADE
                    );
                    CREATE INDEX IF NOT EXISTS idx_bot_room_handoffs_room
                        ON bot_room_handoffs(room_id, status, source_seq);
                    CREATE TABLE IF NOT EXISTS bot_automations (
                        id TEXT PRIMARY KEY,
                        slug TEXT NOT NULL,
                        name TEXT NOT NULL,
                        schedule_kind TEXT NOT NULL,
                        cron_expr TEXT,
                        every_ms INTEGER,
                        once_at TEXT,
                        prompt TEXT NOT NULL,
                        delivery_mode TEXT NOT NULL DEFAULT 'on_change',
                        delivery_target TEXT,
                        enabled INTEGER NOT NULL DEFAULT 1,
                        pause_reason TEXT,
                        consecutive_failures INTEGER NOT NULL DEFAULT 0,
                        max_failures INTEGER NOT NULL DEFAULT 5,
                        last_run_at TEXT,
                        last_output_hash TEXT,
                        pending_due_at TEXT,
                        created_at TEXT NOT NULL,
                        updated_at TEXT NOT NULL
                    );
                    CREATE INDEX IF NOT EXISTS idx_bot_automations_slug
                        ON bot_automations(slug, enabled);
                    CREATE TABLE IF NOT EXISTS bot_automation_runs (
                        id TEXT PRIMARY KEY,
                        rule_id TEXT NOT NULL,
                        slug TEXT NOT NULL,
                        status TEXT NOT NULL,
                        output TEXT,
                        output_hash TEXT,
                        delivered INTEGER NOT NULL DEFAULT 0,
                        delivery_status TEXT,
                        error TEXT,
                        matched_due_at TEXT NOT NULL,
                        started_at TEXT NOT NULL,
                        finished_at TEXT,
                        FOREIGN KEY (rule_id) REFERENCES bot_automations(id) ON DELETE CASCADE
                    );
                    CREATE INDEX IF NOT EXISTS idx_bot_automation_runs_rule
                        ON bot_automation_runs(rule_id, started_at DESC);
                    CREATE TABLE IF NOT EXISTS bot_memories (
                        id TEXT PRIMARY KEY,
                        bot_slug TEXT NOT NULL,
                        source TEXT NOT NULL,
                        content TEXT NOT NULL,
                        tags_json TEXT NOT NULL DEFAULT '[]',
                        normalized_key TEXT NOT NULL,
                        created_at TEXT NOT NULL
                    );
                    CREATE INDEX IF NOT EXISTS idx_bot_memories_slug
                        ON bot_memories(bot_slug, created_at DESC);
                    CREATE VIRTUAL TABLE IF NOT EXISTS bot_memories_fts USING fts5(
                        id UNINDEXED,
                        bot_slug UNINDEXED,
                        content,
                        tags
                    );
                    CREATE TABLE IF NOT EXISTS bot_audit_events (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        category TEXT NOT NULL,
                        action TEXT NOT NULL,
                        bot_slug TEXT,
                        room_id TEXT,
                        detail_json TEXT NOT NULL DEFAULT '{}',
                        created_at TEXT NOT NULL
                    );
                    CREATE INDEX IF NOT EXISTS idx_bot_audit_events_cat
                        ON bot_audit_events(category, id DESC);
                    CREATE TABLE IF NOT EXISTS bot_leases (
                        lease_key TEXT PRIMARY KEY,
                        owner_pid INTEGER NOT NULL,
                        expires_at INTEGER NOT NULL
                    );
                    PRAGMA user_version = 1;",
                )?;
                Ok(())
            })?;
        }
        if version < 2 {
            self.with_savepoint("sp_migrate_v2", |conn| {
                let inner_ver: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
                if inner_ver >= 2 {
                    return Ok(());
                }
                conn.execute_batch(
                    "CREATE TABLE IF NOT EXISTS channels (
                        name TEXT PRIMARY KEY,
                        kind TEXT NOT NULL CHECK (kind IN ('discord', 'slack')),
                        bot_slug TEXT NOT NULL,
                        room_id TEXT,
                        webhook_env TEXT,
                        token_env TEXT,
                        signing_secret_env TEXT,
                        public_key_env TEXT,
                        channel_id TEXT,
                        allowed_channels_json TEXT NOT NULL DEFAULT '[]',
                        allowed_users_json TEXT NOT NULL DEFAULT '[]',
                        require_mention INTEGER NOT NULL DEFAULT 1,
                        created_at TEXT NOT NULL,
                        updated_at TEXT NOT NULL
                    );
                    CREATE INDEX IF NOT EXISTS idx_channels_bot_slug
                        ON channels(bot_slug);
                    CREATE INDEX IF NOT EXISTS idx_channels_kind
                        ON channels(kind);
                    CREATE TABLE IF NOT EXISTS channel_events (
                        channel_name TEXT NOT NULL,
                        event_id TEXT NOT NULL,
                        created_at TEXT NOT NULL,
                        PRIMARY KEY (channel_name, event_id),
                        FOREIGN KEY (channel_name) REFERENCES channels(name) ON DELETE CASCADE
                    );
                    CREATE INDEX IF NOT EXISTS idx_channel_events_created
                        ON channel_events(channel_name, created_at ASC);
                    CREATE TABLE IF NOT EXISTS channel_cursors (
                        channel_name TEXT PRIMARY KEY,
                        cursor TEXT NOT NULL,
                        updated_at TEXT NOT NULL,
                        FOREIGN KEY (channel_name) REFERENCES channels(name) ON DELETE CASCADE
                    );
                    PRAGMA user_version = 2;",
                )?;
                Ok(())
            })?;
        }
        if version < 3 {
            self.with_savepoint("sp_migrate_v3", |conn| {
                let inner_ver: i64 = conn.query_row("PRAGMA user_version;", [], |r| r.get(0))?;
                if inner_ver >= 3 {
                    return Ok(());
                }
                conn.execute_batch(
                    "CREATE TABLE IF NOT EXISTS router_health (
                        provider TEXT NOT NULL,
                        model TEXT NOT NULL,
                        consecutive_failures INTEGER NOT NULL DEFAULT 0,
                        cooldown_until TEXT,
                        last_error_code TEXT,
                        last_latency_ms INTEGER,
                        total_requests INTEGER NOT NULL DEFAULT 0,
                        total_fallbacks INTEGER NOT NULL DEFAULT 0,
                        updated_at TEXT NOT NULL,
                        PRIMARY KEY (provider, model)
                    );
                    CREATE TABLE IF NOT EXISTS router_audit (
                        id INTEGER PRIMARY KEY AUTOINCREMENT,
                        created_at TEXT NOT NULL,
                        profile TEXT NOT NULL,
                        selected_provider TEXT NOT NULL,
                        selected_model TEXT NOT NULL,
                        fallback_count INTEGER NOT NULL DEFAULT 0,
                        status TEXT NOT NULL,
                        latency_ms INTEGER NOT NULL DEFAULT 0
                    );
                    CREATE INDEX IF NOT EXISTS idx_router_audit_created
                        ON router_audit(id DESC);
                    PRAGMA user_version = 3;",
                )?;
                Ok(())
            })?;
        }
        Ok(())
    }

    /// Execute `f` inside an immediate write transaction when outermost (avoiding
    /// deferred read-to-write `SQLITE_BUSY` upgrades), or a nested `SAVEPOINT`
    /// when already inside a transaction.
    pub fn with_savepoint<T, F>(&self, name: &str, f: F) -> Result<T, StoreError>
    where
        F: FnOnce(&Connection) -> Result<T, StoreError>,
    {
        if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') || name.is_empty() {
            return Err(StoreError::InvalidArg(format!(
                "invalid savepoint name '{name}'"
            )));
        }
        if self.conn.is_autocommit() {
            self.conn.execute_batch("BEGIN IMMEDIATE;")?;
            match f(&self.conn) {
                Ok(val) => {
                    self.conn.execute_batch("COMMIT;")?;
                    Ok(val)
                }
                Err(err) => {
                    let _ = self.conn.execute_batch("ROLLBACK;");
                    Err(err)
                }
            }
        } else {
            self.conn.execute_batch(&format!("SAVEPOINT {name};"))?;
            match f(&self.conn) {
                Ok(val) => {
                    self.conn
                        .execute_batch(&format!("RELEASE SAVEPOINT {name};"))?;
                    Ok(val)
                }
                Err(err) => {
                    let _ = self.conn.execute_batch(&format!(
                        "ROLLBACK TO SAVEPOINT {name}; RELEASE SAVEPOINT {name};"
                    ));
                    Err(err)
                }
            }
        }
    }

    pub fn is_lease_held_in_proc(lease_key: &str) -> bool {
        in_proc_leases()
            .lock()
            .map(|held| held.contains_key(lease_key))
            .unwrap_or(false)
    }

    pub fn is_lease_held_by_current_thread(lease_key: &str) -> bool {
        let me = std::thread::current().id();
        in_proc_leases()
            .lock()
            .map(|held| held.get(lease_key).copied() == Some(me))
            .unwrap_or(false)
    }

    pub fn purge_bot_data(&self, slug: &str) -> Result<(), StoreError> {
        let ts = now_iso();
        let mem_lease = format!("memory:{slug}");
        let room_lease_pattern = format!("room-bot:%:{slug}");
        self.with_savepoint("sp_purge_bot", |conn| {
            conn.execute(
                "DELETE FROM bot_memories_fts WHERE bot_slug = ?1",
                params![slug],
            )?;
            conn.execute(
                "DELETE FROM bot_memories WHERE bot_slug = ?1",
                params![slug],
            )?;
            conn.execute(
                "DELETE FROM bot_automation_runs WHERE slug = ?1",
                params![slug],
            )?;
            conn.execute("DELETE FROM bot_automations WHERE slug = ?1", params![slug])?;
            conn.execute(
                "DELETE FROM bot_room_members WHERE slug = ?1",
                params![slug],
            )?;
            conn.execute(
                "UPDATE bot_room_handoffs
                 SET status = 'dead_mail', error = 'bot_removed', updated_at = ?2
                 WHERE to_bot = ?1 AND status IN ('queued', 'running')",
                params![slug, ts],
            )?;
            conn.execute(
                "DELETE FROM bot_leases WHERE lease_key = ?1 OR lease_key LIKE ?2",
                params![mem_lease, room_lease_pattern],
            )?;
            Ok(())
        })
    }

    pub fn claim_schedule_rule_for_tick(
        &self,
        rule_id: &str,
        now_ms_val: i64,
        ttl_ms: i64,
    ) -> Result<Option<ScheduleRule>, StoreError> {
        let lease_key = format!("auto:{rule_id}");
        let pid = std::process::id() as i64;
        self.with_savepoint("sp_claim_sched", |conn| {
            let rule = conn
                .query_row(
                    "SELECT id, slug, name, schedule_kind, cron_expr, every_ms, once_at, prompt,
                            delivery_mode, delivery_target, enabled, pause_reason, consecutive_failures,
                            max_failures, last_run_at, last_output_hash, pending_due_at, created_at, updated_at
                     FROM bot_automations WHERE id = ?1",
                    params![rule_id],
                    map_schedule_row,
                )
                .optional()?;
            let Some(rule) = rule else {
                return Ok(None);
            };
            if !rule.enabled {
                return Ok(None);
            }
            let existing: Option<(i64, i64)> = conn
                .query_row(
                    "SELECT owner_pid, expires_at FROM bot_leases WHERE lease_key = ?1",
                    params![lease_key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((owner_pid, expires_at)) = existing {
                if expires_at > now_ms_val && owner_pid != pid {
                    return Ok(None);
                }
            }
            if let Ok(mut held) = in_proc_leases().lock() {
                if held.contains_key(&lease_key) {
                    if existing.is_some_and(|(_, exp)| exp > now_ms_val) {
                        return Ok(None);
                    }
                    held.remove(&lease_key);
                }
                conn.execute(
                    "INSERT INTO bot_leases(lease_key, owner_pid, expires_at)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(lease_key) DO UPDATE SET owner_pid = excluded.owner_pid, expires_at = excluded.expires_at",
                    params![lease_key, pid, now_ms_val + ttl_ms],
                )?;
                held.insert(lease_key, std::thread::current().id());
                return Ok(Some(rule));
            }
            conn.execute(
                "INSERT INTO bot_leases(lease_key, owner_pid, expires_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(lease_key) DO UPDATE SET owner_pid = excluded.owner_pid, expires_at = excluded.expires_at",
                params![lease_key, pid, now_ms_val + ttl_ms],
            )?;
            Ok(Some(rule))
        })
    }

    pub fn try_acquire_lease(&self, lease_key: &str, ttl_ms: i64) -> Result<bool, StoreError> {
        let now = now_ms();
        let pid = std::process::id() as i64;
        let acquired_db = self.with_savepoint("sp_lease", |conn| {
            let existing: Option<(i64, i64)> = conn
                .query_row(
                    "SELECT owner_pid, expires_at FROM bot_leases WHERE lease_key = ?1",
                    params![lease_key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((owner_pid, expires_at)) = existing {
                if expires_at > now && owner_pid != pid {
                    return Ok(false);
                }
            }
            // Reject concurrent double acquisition in the same process via mutex map.
            if let Ok(mut held) = in_proc_leases().lock() {
                if held.contains_key(lease_key) {
                    if existing.is_some_and(|(_, exp)| exp > now) {
                        return Ok(false);
                    }
                    held.remove(lease_key);
                }
                conn.execute(
                    "INSERT INTO bot_leases(lease_key, owner_pid, expires_at)
                     VALUES (?1, ?2, ?3)
                     ON CONFLICT(lease_key) DO UPDATE SET owner_pid = excluded.owner_pid, expires_at = excluded.expires_at",
                    params![lease_key, pid, now + ttl_ms],
                )?;
                held.insert(lease_key.to_string(), std::thread::current().id());
                return Ok(true);
            }
            conn.execute(
                "INSERT INTO bot_leases(lease_key, owner_pid, expires_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(lease_key) DO UPDATE SET owner_pid = excluded.owner_pid, expires_at = excluded.expires_at",
                params![lease_key, pid, now + ttl_ms],
            )?;
            Ok(true)
        })?;
        Ok(acquired_db)
    }

    pub fn release_lease(&self, lease_key: &str) -> Result<(), StoreError> {
        let pid = std::process::id() as i64;
        let me = std::thread::current().id();
        self.with_savepoint("sp_release_lease", |conn| {
            let mut held = in_proc_leases().lock().unwrap_or_else(|e| e.into_inner());
            if let Some(&owner_tid) = held.get(lease_key) {
                if owner_tid != me {
                    return Ok(());
                }
                held.remove(lease_key);
            }
            conn.execute(
                "DELETE FROM bot_leases WHERE lease_key = ?1 AND owner_pid = ?2",
                params![lease_key, pid],
            )?;
            Ok(())
        })
    }

    pub fn create_room(
        &self,
        name: &str,
        members: &[String],
        max_hops: u32,
        max_turns: u32,
    ) -> Result<RoomState, StoreError> {
        let room_id = format!("room-{}", random_hex(4)?);
        let ts = now_iso();
        let hops = clamp_max_hops(max_hops);
        let turns = clamp_max_turns(max_turns);
        let mut clean_members = Vec::new();
        for m in members {
            validate_bot_slug(m)?;
            if !clean_members.contains(m) {
                clean_members.push(m.clone());
            }
        }
        if clean_members.is_empty() {
            return Err(StoreError::InvalidArg(
                "room must have at least one bot member".to_string(),
            ));
        }

        self.with_savepoint("sp_create_room", |conn| {
            conn.execute(
                "INSERT INTO bot_rooms(id, name, stopped_through_seq, max_hops, max_turns, created_at)
                 VALUES (?1, ?2, 0, ?3, ?4, ?5)",
                params![room_id, name, hops, turns, ts],
            )?;
            for slug in &clean_members {
                conn.execute(
                    "INSERT INTO bot_room_members(room_id, slug, stopped_through_seq, joined_at)
                     VALUES (?1, ?2, 0, ?3)",
                    params![room_id, slug, ts],
                )?;
            }
            Ok(())
        })?;
        let _ = self.append_audit_event(
            "room",
            "create",
            None,
            Some(&room_id),
            json!({ "name": name, "members": clean_members, "max_hops": hops, "max_turns": turns }),
        );
        Ok(RoomState {
            id: room_id,
            name: name.to_string(),
            members: clean_members,
            stopped_through_seq: 0,
            max_hops: hops,
            max_turns: turns,
            created_at: ts,
        })
    }

    pub fn get_room(&self, room_id: &str) -> Result<RoomState, StoreError> {
        let row: Option<(String, String, u64, u32, u32, String)> = self
            .conn
            .query_row(
                "SELECT id, name, stopped_through_seq, max_hops, max_turns, created_at
                 FROM bot_rooms WHERE id = ?1",
                params![room_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, name, stopped_through_seq, max_hops, max_turns, created_at)) = row else {
            return Err(StoreError::RoomNotFound(room_id.to_string()));
        };
        let mut stmt = self
            .conn
            .prepare("SELECT slug FROM bot_room_members WHERE room_id = ?1 ORDER BY slug ASC")?;
        let members = stmt
            .query_map(params![room_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(RoomState {
            id,
            name,
            members,
            stopped_through_seq,
            max_hops,
            max_turns,
            created_at,
        })
    }

    pub fn list_rooms(&self) -> Result<Vec<RoomState>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM bot_rooms ORDER BY created_at DESC")?;
        let ids = stmt
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut rooms = Vec::with_capacity(ids.len());
        for id in ids {
            rooms.push(self.get_room(&id)?);
        }
        Ok(rooms)
    }

    pub fn post_human_message_and_reserve(
        &self,
        room_id: &str,
        sender: &str,
        text: &str,
        mentions: &[String],
    ) -> Result<(RoomMessage, Vec<ReserveHandoffResult>), StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_post_human", |conn| {
            let room: Option<(u64, u32, u32)> = conn
                .query_row(
                    "SELECT stopped_through_seq, max_hops, max_turns FROM bot_rooms WHERE id = ?1",
                    params![room_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((stopped_through_seq, max_hops, max_turns)) = room else {
                return Err(StoreError::RoomNotFound(room_id.to_string()));
            };

            conn.execute(
                "INSERT INTO bot_room_messages(room_id, sender, text, root_human_seq, hop, created_at)
                 VALUES (?1, ?2, ?3, NULL, 0, ?4)",
                params![room_id, sender, text, ts],
            )?;
            let seq = conn.last_insert_rowid() as u64;
            conn.execute(
                "UPDATE bot_room_messages SET root_human_seq = ?1 WHERE sequence = ?1",
                params![seq],
            )?;

            let msg = RoomMessage {
                sequence: seq,
                room_id: room_id.to_string(),
                sender: sender.to_string(),
                text: text.to_string(),
                root_human_seq: Some(seq),
                hop: 0,
                created_at: ts.clone(),
            };
            let reserved = reserve_handoffs_in_conn(
                conn,
                room_id,
                seq,
                seq,
                0,
                mentions,
                max_hops,
                max_turns,
                stopped_through_seq,
                &ts,
            )?;
            Ok((msg, reserved))
        })
    }

    pub fn reserve_followup_handoffs(
        &self,
        room_id: &str,
        source_seq: u64,
        root_human_seq: u64,
        current_hop: u32,
        mentions: &[String],
    ) -> Result<Vec<ReserveHandoffResult>, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_reserve_handoffs", |conn| {
            let room: Option<(u64, u32, u32)> = conn
                .query_row(
                    "SELECT stopped_through_seq, max_hops, max_turns FROM bot_rooms WHERE id = ?1",
                    params![room_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((stopped_through_seq, max_hops, max_turns)) = room else {
                return Err(StoreError::RoomNotFound(room_id.to_string()));
            };
            reserve_handoffs_in_conn(
                conn,
                room_id,
                source_seq,
                root_human_seq,
                current_hop,
                mentions,
                max_hops,
                max_turns,
                stopped_through_seq,
                &ts,
            )
        })
    }

    pub fn claim_next_handoff(
        &self,
        room_id: &str,
        root_human_seq: u64,
    ) -> Result<Option<RoomHandoff>, StoreError> {
        let ts = now_iso();
        let stale_cutoff = chrono::Utc::now() - chrono::Duration::minutes(10);
        let stale_cutoff_iso = stale_cutoff.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        self.with_savepoint("sp_claim_handoff", |conn| {
            let stopped: u64 = conn
                .query_row(
                    "SELECT stopped_through_seq FROM bot_rooms WHERE id = ?1",
                    params![room_id],
                    |r| r.get(0),
                )
                .optional()?
                .ok_or_else(|| StoreError::RoomNotFound(room_id.to_string()))?;
            conn.execute(
                "UPDATE bot_room_handoffs
                 SET status = 'dead_mail', error = 'stale_running_handoff_reaped', updated_at = ?2
                 WHERE room_id = ?1 AND status = 'running' AND updated_at < ?3",
                params![room_id, ts, stale_cutoff_iso],
            )?;
            let row: Option<(String, u64, String, u64, u32, String)> = conn
                .query_row(
                    "SELECT id, source_seq, to_bot, root_human_seq, hop, created_at
                     FROM bot_room_handoffs
                     WHERE room_id = ?1 AND root_human_seq = ?2 AND status = 'queued'
                     ORDER BY source_seq ASC, created_at ASC, rowid ASC
                     LIMIT 1",
                    params![room_id, root_human_seq],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .optional()?;
            let Some((id, source_seq, to_bot, root_seq, hop, created_at)) = row else {
                return Ok(None);
            };
            if is_seq_fenced(source_seq, stopped) {
                conn.execute(
                    "UPDATE bot_room_handoffs
                     SET status = 'cancelled_by_stop', error = 'fenced by stop_room', updated_at = ?2
                     WHERE id = ?1",
                    params![id, ts],
                )?;
                return Ok(Some(RoomHandoff {
                    id,
                    room_id: room_id.to_string(),
                    source_seq,
                    to_bot,
                    root_human_seq: root_seq,
                    hop,
                    status: HandoffStatus::CancelledByStop,
                    reply_seq: None,
                    error: Some("fenced by stop_room".to_string()),
                    created_at,
                    updated_at: ts,
                }));
            }
            conn.execute(
                "UPDATE bot_room_handoffs SET status = 'running', updated_at = ?2 WHERE id = ?1",
                params![id, ts],
            )?;
            Ok(Some(RoomHandoff {
                id,
                room_id: room_id.to_string(),
                source_seq,
                to_bot,
                root_human_seq: root_seq,
                hop,
                status: HandoffStatus::Running,
                reply_seq: None,
                error: None,
                created_at,
                updated_at: ts,
            }))
        })
    }

    pub fn append_bot_reply_and_complete(
        &self,
        handoff: &RoomHandoff,
        reply_text: &str,
        quiet: bool,
    ) -> Result<(HandoffStatus, Option<RoomMessage>), StoreError> {
        let (status, msg, _) =
            self.append_bot_reply_and_reserve_followups(handoff, reply_text, quiet, &[])?;
        Ok((status, msg))
    }

    pub fn append_bot_reply_and_reserve_followups(
        &self,
        handoff: &RoomHandoff,
        reply_text: &str,
        quiet: bool,
        followups: &[String],
    ) -> Result<
        (
            HandoffStatus,
            Option<RoomMessage>,
            Vec<ReserveHandoffResult>,
        ),
        StoreError,
    > {
        let ts = now_iso();
        self.with_savepoint("sp_complete_handoff", |conn| {
            let (stopped, max_hops, max_turns): (u64, u32, u32) = conn
                .query_row(
                    "SELECT stopped_through_seq, max_hops, max_turns FROM bot_rooms WHERE id = ?1",
                    params![handoff.room_id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?
                .ok_or_else(|| StoreError::RoomNotFound(handoff.room_id.clone()))?;
            let current_status: Option<String> = conn
                .query_row(
                    "SELECT status FROM bot_room_handoffs WHERE id = ?1",
                    params![handoff.id],
                    |r| r.get(0),
                )
                .optional()?;
            if current_status.as_deref() == Some("cancelled_by_stop") {
                return Ok((HandoffStatus::CancelledByStop, None, Vec::new()));
            }
            if current_status.as_deref() != Some("running") {
                return Err(StoreError::InvalidArg(format!(
                    "handoff '{}' is not running (status={:?})",
                    handoff.id, current_status
                )));
            }
            if is_seq_fenced(handoff.source_seq, stopped) {
                conn.execute(
                    "UPDATE bot_room_handoffs
                     SET status = 'cancelled_by_stop', error = 'fenced by stop_room', updated_at = ?2
                     WHERE id = ?1 AND status = 'running'",
                    params![handoff.id, ts],
                )?;
                return Ok((HandoffStatus::CancelledByStop, None, Vec::new()));
            }
            if quiet {
                conn.execute(
                    "UPDATE bot_room_handoffs
                     SET status = 'quiet', updated_at = ?2
                     WHERE id = ?1 AND status = 'running'",
                    params![handoff.id, ts],
                )?;
                return Ok((HandoffStatus::Quiet, None, Vec::new()));
            }
            conn.execute(
                "INSERT INTO bot_room_messages(room_id, sender, text, root_human_seq, hop, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    handoff.room_id,
                    handoff.to_bot,
                    reply_text,
                    handoff.root_human_seq,
                    handoff.hop,
                    ts
                ],
            )?;
            let reply_seq = conn.last_insert_rowid() as u64;
            let updated = conn.execute(
                "UPDATE bot_room_handoffs
                 SET status = 'done', reply_seq = ?2, updated_at = ?3
                 WHERE id = ?1 AND status = 'running'",
                params![handoff.id, reply_seq, ts],
            )?;
            if updated != 1 {
                return Err(StoreError::InvalidArg(format!(
                    "handoff '{}' changed state concurrently",
                    handoff.id
                )));
            }
            let reserved = if followups.is_empty() {
                Vec::new()
            } else {
                reserve_handoffs_in_conn(
                    conn,
                    &handoff.room_id,
                    reply_seq,
                    handoff.root_human_seq,
                    handoff.hop,
                    followups,
                    max_hops,
                    max_turns,
                    stopped,
                    &ts,
                )?
            };
            Ok((
                HandoffStatus::Done,
                Some(RoomMessage {
                    sequence: reply_seq,
                    room_id: handoff.room_id.clone(),
                    sender: handoff.to_bot.clone(),
                    text: reply_text.to_string(),
                    root_human_seq: Some(handoff.root_human_seq),
                    hop: handoff.hop,
                    created_at: ts,
                }),
                reserved,
            ))
        })
    }

    pub fn fail_handoff(&self, handoff_id: &str, error: &str) -> Result<(), StoreError> {
        let ts = now_iso();
        self.conn.execute(
            "UPDATE bot_room_handoffs
             SET status = 'dead_mail', error = ?2, updated_at = ?3
             WHERE id = ?1 AND status IN ('queued', 'running')",
            params![handoff_id, error, ts],
        )?;
        Ok(())
    }

    pub fn stop_room(&self, room_id: &str) -> Result<StopRoomResult, StoreError> {
        let ts = now_iso();
        let result = self.with_savepoint("sp_stop_room", |conn| {
            let current_cutoff: Option<u64> = conn
                .query_row(
                    "SELECT stopped_through_seq FROM bot_rooms WHERE id = ?1",
                    params![room_id],
                    |r| r.get(0),
                )
                .optional()?;
            let Some(current_cutoff) = current_cutoff else {
                return Err(StoreError::RoomNotFound(room_id.to_string()));
            };
            let latest_seq: u64 = conn.query_row(
                "SELECT COALESCE(MAX(sequence), 0) FROM bot_room_messages WHERE room_id = ?1",
                params![room_id],
                |r| r.get(0),
            )?;
            let cutoff = compute_stop_cutoff(current_cutoff, latest_seq);
            conn.execute(
                "UPDATE bot_rooms SET stopped_through_seq = ?2 WHERE id = ?1",
                params![room_id, cutoff],
            )?;
            conn.execute(
                "UPDATE bot_room_members SET stopped_through_seq = ?2 WHERE room_id = ?1",
                params![room_id, cutoff],
            )?;
            let cancelled = conn.execute(
                "UPDATE bot_room_handoffs
                 SET status = 'cancelled_by_stop', error = 'stop_room requested', updated_at = ?3
                 WHERE room_id = ?1 AND source_seq <= ?2 AND status IN ('queued', 'running')",
                params![room_id, cutoff, ts],
            )?;
            Ok(StopRoomResult {
                room_id: room_id.to_string(),
                stopped_through_seq: cutoff,
                cancelled_handoffs: cancelled,
            })
        })?;
        let _ = self.append_audit_event(
            "room",
            "stop",
            None,
            Some(room_id),
            json!({
                "stopped_through_seq": result.stopped_through_seq,
                "cancelled_handoffs": result.cancelled_handoffs,
            }),
        );
        Ok(result)
    }

    pub fn count_room_messages(&self, room_id: &str) -> Result<usize, StoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM bot_room_messages WHERE room_id = ?1",
            params![room_id],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    pub fn recent_room_messages(
        &self,
        room_id: &str,
        limit: usize,
    ) -> Result<Vec<RoomMessage>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT sequence, room_id, sender, text, root_human_seq, hop, created_at
             FROM bot_room_messages
             WHERE room_id = ?1
             ORDER BY sequence DESC
             LIMIT ?2",
        )?;
        let mut rows = stmt
            .query_map(params![room_id, limit as i64], |r| {
                Ok(RoomMessage {
                    sequence: r.get(0)?,
                    room_id: r.get(1)?,
                    sender: r.get(2)?,
                    text: r.get(3)?,
                    root_human_seq: r.get(4)?,
                    hop: r.get(5)?,
                    created_at: r.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.reverse();
        Ok(rows)
    }

    pub fn room_message_text(&self, sequence: u64) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT text FROM bot_room_messages WHERE sequence = ?1",
                params![sequence],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn room_messages(
        &self,
        room_id: &str,
        limit: usize,
    ) -> Result<Vec<RoomMessage>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT sequence, room_id, sender, text, root_human_seq, hop, created_at
             FROM bot_room_messages
             WHERE room_id = ?1
             ORDER BY sequence ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![room_id, limit as i64], |r| {
            Ok(RoomMessage {
                sequence: r.get(0)?,
                room_id: r.get(1)?,
                sender: r.get(2)?,
                text: r.get(3)?,
                root_human_seq: r.get(4)?,
                hop: r.get(5)?,
                created_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn room_handoffs(&self, room_id: &str) -> Result<Vec<RoomHandoff>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, room_id, source_seq, to_bot, root_human_seq, hop, status, reply_seq, error, created_at, updated_at
             FROM bot_room_handoffs
             WHERE room_id = ?1
             ORDER BY source_seq ASC, created_at ASC",
        )?;
        let rows = stmt.query_map(params![room_id], |r| {
            let status_s: String = r.get(6)?;
            let status = HandoffStatus::from_str(&status_s).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    6,
                    rusqlite::types::Type::Text,
                    Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
                )
            })?;
            Ok(RoomHandoff {
                id: r.get(0)?,
                room_id: r.get(1)?,
                source_seq: r.get(2)?,
                to_bot: r.get(3)?,
                root_human_seq: r.get(4)?,
                hop: r.get(5)?,
                status,
                reply_seq: r.get(7)?,
                error: r.get(8)?,
                created_at: r.get(9)?,
                updated_at: r.get(10)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_schedule_rule(
        &self,
        slug: &str,
        name: &str,
        kind: ScheduleKind,
        cron_expr: Option<&str>,
        every_ms: Option<u64>,
        once_at: Option<&str>,
        prompt: &str,
        delivery_mode: DeliveryMode,
        delivery_target: Option<&str>,
        enabled: bool,
        pause_reason: Option<&str>,
        max_failures: u32,
    ) -> Result<ScheduleRule, StoreError> {
        if matches!(delivery_mode, DeliveryMode::Discord | DeliveryMode::Slack)
            && delivery_target
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_none()
        {
            return Err(StoreError::InvalidArg(format!(
                "delivery mode '{}' requires a channel name or webhook env var target",
                delivery_mode.as_str()
            )));
        }
        let id = format!("sch-{}", random_hex(5)?);
        let ts = now_iso();
        self.conn.execute(
            "INSERT INTO bot_automations(
                id, slug, name, schedule_kind, cron_expr, every_ms, once_at, prompt,
                delivery_mode, delivery_target, enabled, pause_reason, consecutive_failures,
                max_failures, last_run_at, last_output_hash, pending_due_at, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0, ?13, NULL, NULL, NULL, ?14, ?14)",
            params![
                id,
                slug,
                name,
                kind.as_str(),
                cron_expr,
                every_ms.map(|v| v as i64),
                once_at,
                prompt,
                delivery_mode.as_str(),
                delivery_target,
                i32::from(enabled),
                pause_reason,
                max_failures,
                ts
            ],
        )?;
        self.get_schedule_rule(&id)
    }

    pub fn get_schedule_rule(&self, id: &str) -> Result<ScheduleRule, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, slug, name, schedule_kind, cron_expr, every_ms, once_at, prompt,
                        delivery_mode, delivery_target, enabled, pause_reason, consecutive_failures,
                        max_failures, last_run_at, last_output_hash, pending_due_at, created_at, updated_at
                 FROM bot_automations WHERE id = ?1",
                params![id],
                map_schedule_row,
            )
            .optional()?;
        row.ok_or_else(|| StoreError::RuleNotFound(id.to_string()))
    }

    pub fn list_schedule_rules(&self, slug: Option<&str>) -> Result<Vec<ScheduleRule>, StoreError> {
        if let Some(s) = slug {
            let mut stmt = self.conn.prepare(
                "SELECT id, slug, name, schedule_kind, cron_expr, every_ms, once_at, prompt,
                        delivery_mode, delivery_target, enabled, pause_reason, consecutive_failures,
                        max_failures, last_run_at, last_output_hash, pending_due_at, created_at, updated_at
                 FROM bot_automations WHERE slug = ?1 ORDER BY created_at ASC",
            )?;
            let rows = stmt.query_map(params![s], map_schedule_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, slug, name, schedule_kind, cron_expr, every_ms, once_at, prompt,
                        delivery_mode, delivery_target, enabled, pause_reason, consecutive_failures,
                        max_failures, last_run_at, last_output_hash, pending_due_at, created_at, updated_at
                 FROM bot_automations ORDER BY created_at ASC",
            )?;
            let rows = stmt.query_map([], map_schedule_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    pub fn remove_schedule_rule(&self, id: &str) -> Result<bool, StoreError> {
        let count = self
            .conn
            .execute("DELETE FROM bot_automations WHERE id = ?1", params![id])?;
        Ok(count > 0)
    }

    pub fn set_pending_due_at(&self, id: &str, due_at: Option<&str>) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE bot_automations SET pending_due_at = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, due_at, now_iso()],
        )?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_schedule_run_success(
        &self,
        rule_id: &str,
        slug: &str,
        status: &str,
        output: &str,
        output_hash: &str,
        delivered: bool,
        delivery_status: &str,
        matched_due_at: &str,
        disable_after: bool,
        pause_reason: Option<&str>,
    ) -> Result<ScheduleRun, StoreError> {
        let run_id = format!("run-{}", random_hex(5)?);
        let ts = now_iso();
        self.with_savepoint("sp_sched_success", |conn| {
            conn.execute(
                "INSERT INTO bot_automation_runs(
                    id, rule_id, slug, status, output, output_hash, delivered, delivery_status,
                    error, matched_due_at, started_at, finished_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, NULL, ?9, ?10, ?10)",
                params![
                    run_id,
                    rule_id,
                    slug,
                    status,
                    output,
                    output_hash,
                    i32::from(delivered),
                    delivery_status,
                    matched_due_at,
                    ts
                ],
            )?;
            let enabled = if disable_after { 0 } else { 1 };
            conn.execute(
                "UPDATE bot_automations
                 SET consecutive_failures = 0, last_run_at = ?2, last_output_hash = ?3,
                     pending_due_at = NULL,
                     enabled = CASE WHEN pause_reason = 'manual' THEN 0 ELSE ?4 END,
                     pause_reason = CASE WHEN pause_reason = 'manual' THEN 'manual' ELSE ?5 END,
                     updated_at = ?2
                 WHERE id = ?1",
                params![rule_id, ts, output_hash, enabled, pause_reason],
            )?;
            Ok(())
        })?;
        Ok(ScheduleRun {
            id: run_id,
            rule_id: rule_id.to_string(),
            slug: slug.to_string(),
            status: status.to_string(),
            output: Some(output.to_string()),
            output_hash: Some(output_hash.to_string()),
            delivered,
            delivery_status: Some(delivery_status.to_string()),
            error: None,
            matched_due_at: matched_due_at.to_string(),
            started_at: ts.clone(),
            finished_at: Some(ts),
            router_trace: None,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_schedule_run_failure(
        &self,
        rule_id: &str,
        slug: &str,
        error: &str,
        matched_due_at: &str,
        next_failures: u32,
        enabled: bool,
        pause_reason: Option<&str>,
    ) -> Result<ScheduleRun, StoreError> {
        let run_id = format!("run-{}", random_hex(5)?);
        let ts = now_iso();
        self.with_savepoint("sp_sched_fail", |conn| {
            conn.execute(
                "INSERT INTO bot_automation_runs(
                    id, rule_id, slug, status, output, output_hash, delivered, delivery_status,
                    error, matched_due_at, started_at, finished_at
                 ) VALUES (?1, ?2, ?3, 'error', NULL, NULL, 0, 'error', ?4, ?5, ?6, ?6)",
                params![run_id, rule_id, slug, error, matched_due_at, ts],
            )?;
            conn.execute(
                "UPDATE bot_automations
                 SET consecutive_failures = ?2, enabled = ?3, pause_reason = ?4,
                     pending_due_at = NULL, updated_at = ?5
                 WHERE id = ?1",
                params![rule_id, next_failures, i32::from(enabled), pause_reason, ts],
            )?;
            Ok(())
        })?;
        Ok(ScheduleRun {
            id: run_id,
            rule_id: rule_id.to_string(),
            slug: slug.to_string(),
            status: "error".to_string(),
            output: None,
            output_hash: None,
            delivered: false,
            delivery_status: Some("error".to_string()),
            error: Some(error.to_string()),
            matched_due_at: matched_due_at.to_string(),
            started_at: ts.clone(),
            finished_at: Some(ts),
            router_trace: None,
        })
    }

    pub fn add_memory(
        &self,
        bot_slug: &str,
        source: &str,
        content: &str,
        tags: &[String],
    ) -> Result<MemoryEntry, StoreError> {
        let id = format!("mem-{}", random_hex(5)?);
        let ts = now_iso();
        let clean = content.split_whitespace().collect::<Vec<_>>().join(" ");
        let normalized_key = normalize_memory_fact(&clean);
        let tags_json = serde_json::to_string(tags)?;
        let tags_joined = tags.join(" ");

        self.with_savepoint("sp_add_mem", |conn| {
            conn.execute(
                "INSERT INTO bot_memories(id, bot_slug, source, content, tags_json, normalized_key, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, bot_slug, source, clean, tags_json, normalized_key, ts],
            )?;
            conn.execute(
                "INSERT INTO bot_memories_fts(id, bot_slug, content, tags)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, bot_slug, clean, tags_joined],
            )?;
            Ok(())
        })?;

        Ok(MemoryEntry {
            id,
            bot_slug: bot_slug.to_string(),
            source: source.to_string(),
            content: clean,
            tags: tags.to_vec(),
            normalized_key,
            created_at: ts,
        })
    }

    pub fn list_memories(
        &self,
        bot_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryEntry>, StoreError> {
        if let Some(slug) = bot_slug {
            let mut stmt = self.conn.prepare(
                "SELECT id, bot_slug, source, content, tags_json, normalized_key, created_at
                 FROM bot_memories WHERE bot_slug = ?1 ORDER BY created_at DESC LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![slug, limit as i64], map_memory_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT id, bot_slug, source, content, tags_json, normalized_key, created_at
                 FROM bot_memories ORDER BY created_at DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit as i64], map_memory_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    pub fn search_memories(
        &self,
        query: &str,
        bot_slug: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryEntry>, StoreError> {
        let fts_q = sanitize_fts_query(query);
        if fts_q.is_empty() {
            return self.list_memories(bot_slug, limit);
        }
        if let Some(slug) = bot_slug {
            let mut stmt = self.conn.prepare(
                "SELECT m.id, m.bot_slug, m.source, m.content, m.tags_json, m.normalized_key, m.created_at
                 FROM bot_memories_fts f
                 JOIN bot_memories m ON m.id = f.id
                 WHERE bot_memories_fts MATCH ?1 AND m.bot_slug = ?2
                 ORDER BY rank
                 LIMIT ?3",
            )?;
            let rows = stmt.query_map(params![fts_q, slug, limit as i64], map_memory_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT m.id, m.bot_slug, m.source, m.content, m.tags_json, m.normalized_key, m.created_at
                 FROM bot_memories_fts f
                 JOIN bot_memories m ON m.id = f.id
                 WHERE bot_memories_fts MATCH ?1
                 ORDER BY rank
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![fts_q, limit as i64], map_memory_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    pub fn count_memories(&self, bot_slug: &str) -> Result<(usize, usize), StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT content FROM bot_memories WHERE bot_slug = ?1")?;
        let mut count = 0usize;
        let mut weight = 0usize;
        let mut rows = stmt.query(params![bot_slug])?;
        while let Some(row) = rows.next()? {
            let content: String = row.get(0)?;
            count += 1;
            weight = weight.saturating_add(text_token_weight(&content));
        }
        Ok((count, weight.div_ceil(4)))
    }

    pub fn add_memories_batch(
        &self,
        bot_slug: &str,
        entries: &[(String, String, Vec<String>)],
    ) -> Result<usize, StoreError> {
        self.with_savepoint("sp_compact_mem", |conn| {
            let mut inserted = 0usize;
            for (source, content, tags) in entries {
                let clean = content.split_whitespace().collect::<Vec<_>>().join(" ");
                if clean.is_empty() {
                    continue;
                }
                let normalized_key = normalize_memory_fact(&clean);
                let exists: Option<String> = conn
                    .query_row(
                        "SELECT id FROM bot_memories WHERE bot_slug = ?1 AND normalized_key = ?2 LIMIT 1",
                        params![bot_slug, normalized_key],
                        |r| r.get(0),
                    )
                    .optional()?;
                if exists.is_some() {
                    continue;
                }
                let id = format!("mem-{}", random_hex(5)?);
                let ts = now_iso();
                let tags_json = serde_json::to_string(tags)?;
                let tags_joined = tags.join(" ");
                conn.execute(
                    "INSERT INTO bot_memories(id, bot_slug, source, content, tags_json, normalized_key, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![id, bot_slug, source, clean, tags_json, normalized_key, ts],
                )?;
                conn.execute(
                    "INSERT INTO bot_memories_fts(id, bot_slug, content, tags)
                     VALUES (?1, ?2, ?3, ?4)",
                    params![id, bot_slug, clean, tags_joined],
                )?;
                inserted += 1;
            }
            Ok(inserted)
        })
    }

    pub fn search_memories_recall(
        &self,
        query: &str,
        bot_slug: &str,
        limit: usize,
    ) -> Result<Vec<MemoryEntry>, StoreError> {
        let fts_q = sanitize_fts_recall_query(query);
        if fts_q.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.bot_slug, m.source, m.content, m.tags_json, m.normalized_key, m.created_at
             FROM bot_memories_fts f
             JOIN bot_memories m ON m.id = f.id
             WHERE bot_memories_fts MATCH ?1 AND m.bot_slug = ?2
             ORDER BY rank
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![fts_q, bot_slug, limit as i64], map_memory_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn find_memory_slug(&self, id: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT bot_slug FROM bot_memories WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn forget_memory(&self, id: &str) -> Result<Option<(String, String)>, StoreError> {
        let res = self.with_savepoint("sp_forget_mem", |conn| {
            let found: Option<(String, String)> = conn
                .query_row(
                    "SELECT bot_slug, normalized_key FROM bot_memories WHERE id = ?1",
                    params![id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let Some((slug, norm_key)) = found else {
                return Ok(None);
            };
            conn.execute("DELETE FROM bot_memories WHERE id = ?1", params![id])?;
            conn.execute("DELETE FROM bot_memories_fts WHERE id = ?1", params![id])?;
            conn.execute_batch(
                "INSERT INTO bot_memories_fts(bot_memories_fts) VALUES('optimize');",
            )?;
            Ok(Some((slug, norm_key)))
        })?;
        if res.is_some() {
            // Overwrite freed pages and truncate WAL frames best-effort so forgotten text does not linger.
            let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        }
        Ok(res)
    }

    pub fn append_audit_event(
        &self,
        category: &str,
        action: &str,
        bot_slug: Option<&str>,
        room_id: Option<&str>,
        detail: serde_json::Value,
    ) -> Result<AuditEvent, StoreError> {
        let ts = now_iso();
        let detail_json = serde_json::to_string(&detail)?;
        self.conn.execute(
            "INSERT INTO bot_audit_events(category, action, bot_slug, room_id, detail_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![category, action, bot_slug, room_id, detail_json, ts],
        )?;
        let id = self.conn.last_insert_rowid() as u64;
        Ok(AuditEvent {
            id,
            category: category.to_string(),
            action: action.to_string(),
            bot_slug: bot_slug.map(str::to_string),
            room_id: room_id.map(str::to_string),
            detail,
            created_at: ts,
        })
    }

    pub fn list_audit_events(&self, limit: usize) -> Result<Vec<AuditEvent>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, category, action, bot_slug, room_id, detail_json, created_at
             FROM bot_audit_events ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            let detail_s: String = r.get(5)?;
            let detail = serde_json::from_str(&detail_s).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    5,
                    rusqlite::types::Type::Text,
                    Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
                )
            })?;
            Ok(AuditEvent {
                id: r.get(0)?,
                category: r.get(1)?,
                action: r.get(2)?,
                bot_slug: r.get(3)?,
                room_id: r.get(4)?,
                detail,
                created_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn add_channel(&self, cfg: &ChannelConfig) -> Result<ChannelConfig, StoreError> {
        validate_channel_name(&cfg.name)?;
        validate_bot_slug(&cfg.bot_slug)?;
        if let Some(ref v) = cfg.webhook_env {
            validate_env_var_name("webhook_env", v)?;
        }
        if let Some(ref v) = cfg.token_env {
            validate_env_var_name("token_env", v)?;
        }
        if let Some(ref v) = cfg.signing_secret_env {
            validate_env_var_name("signing_secret_env", v)?;
        }
        if let Some(ref v) = cfg.public_key_env {
            validate_env_var_name("public_key_env", v)?;
        }
        if let Some(ref id) = cfg.channel_id {
            validate_channel_id(cfg.kind, id)?;
        }
        let allowed_channels_json = serde_json::to_string(&cfg.allowed_channels)?;
        let allowed_users_json = serde_json::to_string(&cfg.allowed_users)?;
        let ts = now_iso();
        let created_at = if cfg.created_at.trim().is_empty() {
            ts.clone()
        } else {
            cfg.created_at.clone()
        };
        let updated_at = ts;

        self.with_savepoint("sp_add_channel", |conn| {
            let exists: Option<String> = conn
                .query_row(
                    "SELECT name FROM channels WHERE name = ?1",
                    params![cfg.name],
                    |r| r.get(0),
                )
                .optional()?;
            if exists.is_some() {
                return Err(StoreError::ChannelExists(cfg.name.clone()));
            }
            conn.execute(
                "INSERT INTO channels(
                    name, kind, bot_slug, room_id, webhook_env, token_env,
                    signing_secret_env, public_key_env, channel_id,
                    allowed_channels_json, allowed_users_json, require_mention,
                    created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
                params![
                    cfg.name,
                    cfg.kind.as_str(),
                    cfg.bot_slug,
                    cfg.room_id,
                    cfg.webhook_env,
                    cfg.token_env,
                    cfg.signing_secret_env,
                    cfg.public_key_env,
                    cfg.channel_id,
                    allowed_channels_json,
                    allowed_users_json,
                    i32::from(cfg.require_mention),
                    created_at,
                    updated_at,
                ],
            )?;
            Ok(())
        })?;
        let mut stored = cfg.clone();
        stored.created_at = created_at;
        stored.updated_at = updated_at;
        Ok(stored)
    }

    pub fn get_channel(&self, name: &str) -> Result<ChannelConfig, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT name, kind, bot_slug, room_id, webhook_env, token_env,
                        signing_secret_env, public_key_env, channel_id,
                        allowed_channels_json, allowed_users_json, require_mention,
                        created_at, updated_at
                 FROM channels WHERE name = ?1",
                params![name],
                map_channel_row,
            )
            .optional()?;
        row.ok_or_else(|| StoreError::ChannelNotFound(name.to_string()))
    }

    pub fn list_channels(
        &self,
        kind: Option<ChannelKind>,
    ) -> Result<Vec<ChannelConfig>, StoreError> {
        if let Some(k) = kind {
            let mut stmt = self.conn.prepare(
                "SELECT name, kind, bot_slug, room_id, webhook_env, token_env,
                        signing_secret_env, public_key_env, channel_id,
                        allowed_channels_json, allowed_users_json, require_mention,
                        created_at, updated_at
                 FROM channels WHERE kind = ?1 ORDER BY name ASC",
            )?;
            let rows = stmt.query_map(params![k.as_str()], map_channel_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        } else {
            let mut stmt = self.conn.prepare(
                "SELECT name, kind, bot_slug, room_id, webhook_env, token_env,
                        signing_secret_env, public_key_env, channel_id,
                        allowed_channels_json, allowed_users_json, require_mention,
                        created_at, updated_at
                 FROM channels ORDER BY name ASC",
            )?;
            let rows = stmt.query_map([], map_channel_row)?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        }
    }

    pub fn list_channels_for_bot(&self, bot_slug: &str) -> Result<Vec<String>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM channels WHERE bot_slug = ?1 ORDER BY name ASC")?;
        let rows = stmt.query_map(params![bot_slug], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn remove_channel(&self, name: &str) -> Result<bool, StoreError> {
        self.with_savepoint("sp_remove_channel", |conn| {
            let count = conn.execute("DELETE FROM channels WHERE name = ?1", params![name])?;
            Ok(count > 0)
        })
    }

    pub fn record_channel_event_if_new(
        &self,
        channel_name: &str,
        event_id: &str,
        max_events: usize,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_channel_event", |conn| {
            let inserted = conn.execute(
                "INSERT OR IGNORE INTO channel_events(channel_name, event_id, created_at)
                 VALUES (?1, ?2, ?3)",
                params![channel_name, event_id, ts],
            )?;
            if inserted > 0 && max_events > 0 {
                prune_channel_events_in_conn(conn, channel_name, max_events)?;
            }
            Ok(inserted > 0)
        })
    }

    pub fn has_channel_event(
        &self,
        channel_name: &str,
        event_id: &str,
    ) -> Result<bool, StoreError> {
        let found: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM channel_events WHERE channel_name = ?1 AND event_id = ?2 LIMIT 1",
                params![channel_name, event_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn record_channel_events_if_all_new(
        &self,
        channel_name: &str,
        event_ids: &[String],
        max_events: usize,
    ) -> Result<bool, StoreError> {
        let clean: Vec<&str> = event_ids
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if clean.is_empty() {
            return Ok(true);
        }
        let ts = now_iso();
        self.with_savepoint("sp_channel_events_multi", |conn| {
            for ev in &clean {
                let exists: Option<i64> = conn
                    .query_row(
                        "SELECT 1 FROM channel_events WHERE channel_name = ?1 AND event_id = ?2 LIMIT 1",
                        params![channel_name, ev],
                        |r| r.get(0),
                    )
                    .optional()?;
                if exists.is_some() {
                    return Ok(false);
                }
            }
            for ev in &clean {
                conn.execute(
                    "INSERT OR IGNORE INTO channel_events(channel_name, event_id, created_at)
                     VALUES (?1, ?2, ?3)",
                    params![channel_name, ev, ts],
                )?;
            }
            if max_events > 0 {
                prune_channel_events_in_conn(conn, channel_name, max_events)?;
            }
            Ok(true)
        })
    }

    pub fn delete_channel_events(
        &self,
        channel_name: &str,
        event_ids: &[String],
    ) -> Result<(), StoreError> {
        self.with_savepoint("sp_del_channel_evts", |conn| {
            for ev in event_ids {
                let trimmed = ev.trim();
                if !trimmed.is_empty() {
                    conn.execute(
                        "DELETE FROM channel_events WHERE channel_name = ?1 AND event_id = ?2",
                        params![channel_name, trimmed],
                    )?;
                }
            }
            Ok(())
        })
    }

    pub fn get_channel_cursor(&self, channel_name: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT cursor FROM channel_cursors WHERE channel_name = ?1",
                params![channel_name],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_channel_cursor(&self, channel_name: &str, cursor: &str) -> Result<(), StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_channel_cursor", |conn| {
            conn.execute(
                "INSERT INTO channel_cursors(channel_name, cursor, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(channel_name) DO UPDATE SET cursor = excluded.cursor, updated_at = excluded.updated_at",
                params![channel_name, cursor, ts],
            )?;
            Ok(())
        })
    }

    pub fn record_event_and_advance_cursor(
        &self,
        channel_name: &str,
        event_id: &str,
        cursor: &str,
        max_events: usize,
    ) -> Result<bool, StoreError> {
        let ts = now_iso();
        self.with_savepoint("sp_channel_evt_cur", |conn| {
            let inserted = conn.execute(
                "INSERT OR IGNORE INTO channel_events(channel_name, event_id, created_at)
                 VALUES (?1, ?2, ?3)",
                params![channel_name, event_id, ts],
            )?;
            if inserted > 0 && max_events > 0 {
                prune_channel_events_in_conn(conn, channel_name, max_events)?;
            }
            conn.execute(
                "INSERT INTO channel_cursors(channel_name, cursor, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(channel_name) DO UPDATE SET cursor = excluded.cursor, updated_at = excluded.updated_at",
                params![channel_name, cursor, ts],
            )?;
            Ok(inserted > 0)
        })
    }

    pub fn get_router_health(
        &self,
        provider: &str,
        model: &str,
    ) -> Result<Option<RouterHealthRow>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT provider, model, consecutive_failures, cooldown_until, last_error_code,
                        last_latency_ms, total_requests, total_fallbacks, updated_at
                 FROM router_health WHERE provider = ?1 AND model = ?2",
                params![provider, model],
                map_router_health_row,
            )
            .optional()?)
    }

    pub fn list_router_health(&self) -> Result<Vec<RouterHealthRow>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT provider, model, consecutive_failures, cooldown_until, last_error_code,
                    last_latency_ms, total_requests, total_fallbacks, updated_at
             FROM router_health ORDER BY provider ASC, model ASC",
        )?;
        let rows = stmt.query_map([], map_router_health_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn record_router_success(
        &self,
        provider: &str,
        model: &str,
        latency_ms: u64,
        used_fallback: bool,
    ) -> Result<RouterHealthRow, StoreError> {
        let ts = now_iso();
        let fb_inc = i64::from(used_fallback);
        let lat_i = latency_ms.min(i64::MAX as u64) as i64;
        self.with_savepoint("sp_router_ok", |conn| {
            conn.execute(
                "INSERT INTO router_health(
                    provider, model, consecutive_failures, cooldown_until, last_error_code,
                    last_latency_ms, total_requests, total_fallbacks, updated_at
                 ) VALUES (?1, ?2, 0, NULL, NULL, ?3, 1, ?4, ?5)
                 ON CONFLICT(provider, model) DO UPDATE SET
                    consecutive_failures = 0,
                    cooldown_until = NULL,
                    last_error_code = NULL,
                    last_latency_ms = excluded.last_latency_ms,
                    total_requests = router_health.total_requests + 1,
                    total_fallbacks = router_health.total_fallbacks + ?4,
                    updated_at = excluded.updated_at",
                params![provider, model, lat_i, fb_inc, ts],
            )?;
            conn.query_row(
                "SELECT provider, model, consecutive_failures, cooldown_until, last_error_code,
                        last_latency_ms, total_requests, total_fallbacks, updated_at
                 FROM router_health WHERE provider = ?1 AND model = ?2",
                params![provider, model],
                map_router_health_row,
            )
            .map_err(StoreError::from)
        })
    }

    pub fn record_router_failure(
        &self,
        provider: &str,
        model: &str,
        error_code: &str,
        latency_ms: u64,
        cooldown_secs: u64,
        counted_as_fallback: bool,
    ) -> Result<RouterHealthRow, StoreError> {
        let now = Utc::now();
        let ts = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let lat_i = latency_ms.min(i64::MAX as u64) as i64;
        let fb_inc = i64::from(counted_as_fallback);
        let safe_code = sanitize_router_error_code(error_code);
        let safe_cooldown = cooldown_secs.min(86_400) as i64;

        self.with_savepoint("sp_router_fail", |conn| {
            let prev_failures: u32 = conn
                .query_row(
                    "SELECT consecutive_failures FROM router_health WHERE provider = ?1 AND model = ?2",
                    params![provider, model],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(0);
            let next_failures = prev_failures.saturating_add(1);
            let cooldown_until = if should_trip_circuit_breaker(next_failures) && safe_cooldown > 0
            {
                Some(
                    (now + chrono::Duration::seconds(safe_cooldown))
                        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
                )
            } else {
                None
            };
            conn.execute(
                "INSERT INTO router_health(
                    provider, model, consecutive_failures, cooldown_until, last_error_code,
                    last_latency_ms, total_requests, total_fallbacks, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 1, ?7, ?8)
                 ON CONFLICT(provider, model) DO UPDATE SET
                    consecutive_failures = ?3,
                    cooldown_until = COALESCE(?4, router_health.cooldown_until),
                    last_error_code = excluded.last_error_code,
                    last_latency_ms = excluded.last_latency_ms,
                    total_requests = router_health.total_requests + 1,
                    total_fallbacks = router_health.total_fallbacks + ?7,
                    updated_at = excluded.updated_at",
                params![
                    provider,
                    model,
                    next_failures,
                    cooldown_until,
                    safe_code,
                    lat_i,
                    fb_inc,
                    ts
                ],
            )?;
            conn.query_row(
                "SELECT provider, model, consecutive_failures, cooldown_until, last_error_code,
                        last_latency_ms, total_requests, total_fallbacks, updated_at
                 FROM router_health WHERE provider = ?1 AND model = ?2",
                params![provider, model],
                map_router_health_row,
            )
            .map_err(StoreError::from)
        })
    }

    pub fn reset_router_health(&self, provider: Option<&str>) -> Result<usize, StoreError> {
        self.with_savepoint("sp_router_reset", |conn| {
            let count = if let Some(p) = provider {
                conn.execute("DELETE FROM router_health WHERE provider = ?1", params![p])?
            } else {
                conn.execute("DELETE FROM router_health", [])?
            };
            Ok(count)
        })
    }

    pub fn append_router_audit(
        &self,
        profile: &str,
        selected_provider: &str,
        selected_model: &str,
        fallback_count: u32,
        status: &str,
        latency_ms: u64,
    ) -> Result<RouterAuditRow, StoreError> {
        let ts = now_iso();
        let safe_status = sanitize_router_error_code(status);
        let lat_i = latency_ms.min(i64::MAX as u64) as i64;
        self.with_savepoint("sp_router_audit", |conn| {
            conn.execute(
                "INSERT INTO router_audit(
                    created_at, profile, selected_provider, selected_model,
                    fallback_count, status, latency_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    ts,
                    profile,
                    selected_provider,
                    selected_model,
                    fallback_count,
                    safe_status,
                    lat_i
                ],
            )?;
            let id = conn.last_insert_rowid() as u64;
            conn.execute(
                "DELETE FROM router_audit
                 WHERE id NOT IN (
                     SELECT id FROM router_audit ORDER BY id DESC LIMIT ?1
                 )",
                params![ROUTER_AUDIT_MAX_ROWS as i64],
            )?;
            Ok(RouterAuditRow {
                id,
                created_at: ts,
                profile: profile.to_string(),
                selected_provider: selected_provider.to_string(),
                selected_model: selected_model.to_string(),
                fallback_count,
                status: safe_status,
                latency_ms,
            })
        })
    }

    pub fn list_router_audit(&self, limit: usize) -> Result<Vec<RouterAuditRow>, StoreError> {
        let capped = limit.min(ROUTER_AUDIT_MAX_ROWS);
        let mut stmt = self.conn.prepare(
            "SELECT id, created_at, profile, selected_provider, selected_model,
                    fallback_count, status, latency_ms
             FROM router_audit ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![capped as i64], |r| {
            let lat: i64 = r.get(7)?;
            Ok(RouterAuditRow {
                id: r.get(0)?,
                created_at: r.get(1)?,
                profile: r.get(2)?,
                selected_provider: r.get(3)?,
                selected_model: r.get(4)?,
                fallback_count: r.get(5)?,
                status: r.get(6)?,
                latency_ms: lat.max(0) as u64,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }
}

#[allow(clippy::too_many_arguments)]
fn reserve_handoffs_in_conn(
    conn: &Connection,
    room_id: &str,
    source_seq: u64,
    root_human_seq: u64,
    current_hop: u32,
    mentions: &[String],
    max_hops: u32,
    max_turns: u32,
    stopped_through_seq: u64,
    ts: &str,
) -> Result<Vec<ReserveHandoffResult>, StoreError> {
    let mut used_turns: u32 = conn.query_row(
        "SELECT COUNT(*) FROM bot_room_handoffs
         WHERE room_id = ?1 AND root_human_seq = ?2
           AND status IN ('queued', 'running', 'done', 'quiet', 'dead_mail')",
        params![room_id, root_human_seq],
        |r| r.get(0),
    )?;
    let mut out = Vec::new();
    for target in mentions {
        let exists: Option<String> = conn
            .query_row(
                "SELECT id FROM bot_room_handoffs WHERE room_id = ?1 AND source_seq = ?2 AND to_bot = ?3",
                params![room_id, source_seq, target],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_some() {
            continue;
        }
        let id = format!("ho-{}", random_hex(5)?);
        let decision = decide_handoff(
            current_hop,
            used_turns,
            max_hops,
            max_turns,
            source_seq,
            stopped_through_seq,
        );
        let (status, hop, error, decision_label) = match decision {
            HandoffDecision::Queue {
                next_hop,
                next_turns,
            } => {
                used_turns = next_turns;
                (HandoffStatus::Queued, next_hop, None, "queued")
            }
            HandoffDecision::CappedHop => (
                HandoffStatus::Capped,
                current_hop.saturating_add(1),
                Some(format!("hop cap ({max_hops}) reached")),
                "capped_hop",
            ),
            HandoffDecision::CappedTurns => (
                HandoffStatus::Capped,
                current_hop.saturating_add(1),
                Some(format!("turn budget ({max_turns}) reached")),
                "capped_turns",
            ),
            HandoffDecision::CancelledByStop => (
                HandoffStatus::CancelledByStop,
                current_hop.saturating_add(1),
                Some("fenced by stop_room".to_string()),
                "cancelled_by_stop",
            ),
        };
        conn.execute(
            "INSERT INTO bot_room_handoffs(
                id, room_id, source_seq, to_bot, root_human_seq, hop, status,
                reply_seq, error, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8, ?9, ?9)",
            params![
                id,
                room_id,
                source_seq,
                target,
                root_human_seq,
                hop,
                status.as_str(),
                error,
                ts
            ],
        )?;
        out.push(ReserveHandoffResult {
            handoff: RoomHandoff {
                id,
                room_id: room_id.to_string(),
                source_seq,
                to_bot: target.clone(),
                root_human_seq,
                hop,
                status,
                reply_seq: None,
                error,
                created_at: ts.to_string(),
                updated_at: ts.to_string(),
            },
            decision: decision_label.to_string(),
        });
    }
    Ok(out)
}

fn is_sqlite_busy(err: &rusqlite::Error) -> bool {
    matches!(
        err,
        rusqlite::Error::SqliteFailure(e, _)
            if matches!(
                e.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            )
    )
}

fn tombstone_hash_key(normalized_key: &str) -> String {
    format!("sha256:{}", sha256_hex(normalized_key.as_bytes()))
}

fn in_proc_leases(
) -> &'static std::sync::Mutex<std::collections::BTreeMap<String, std::thread::ThreadId>> {
    static HELD: std::sync::OnceLock<
        std::sync::Mutex<std::collections::BTreeMap<String, std::thread::ThreadId>>,
    > = std::sync::OnceLock::new();
    HELD.get_or_init(|| std::sync::Mutex::new(std::collections::BTreeMap::new()))
}

fn map_schedule_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ScheduleRule> {
    let kind_s: String = r.get(3)?;
    let delivery_s: String = r.get(8)?;
    let every_raw: Option<i64> = r.get(5)?;
    let enabled_i: i32 = r.get(10)?;
    let schedule_kind = ScheduleKind::from_str(&kind_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            3,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        )
    })?;
    let delivery_mode = DeliveryMode::from_str(&delivery_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            8,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        )
    })?;
    let every_ms = match every_raw {
        None => None,
        Some(v) if v >= 0 => Some(v as u64),
        Some(v) => {
            return Err(rusqlite::Error::FromSqlConversionFailure(
                5,
                rusqlite::types::Type::Integer,
                Box::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("negative every_ms {v}"),
                )),
            ));
        }
    };
    Ok(ScheduleRule {
        id: r.get(0)?,
        slug: r.get(1)?,
        name: r.get(2)?,
        schedule_kind,
        cron_expr: r.get(4)?,
        every_ms,
        once_at: r.get(6)?,
        prompt: r.get(7)?,
        delivery_mode,
        delivery_target: r.get(9)?,
        enabled: enabled_i != 0,
        pause_reason: r.get(11)?,
        consecutive_failures: r.get(12)?,
        max_failures: r.get(13)?,
        last_run_at: r.get(14)?,
        last_output_hash: r.get(15)?,
        pending_due_at: r.get(16)?,
        created_at: r.get(17)?,
        updated_at: r.get(18)?,
    })
}

fn map_memory_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryEntry> {
    let tags_json: String = r.get(4)?;
    let tags: Vec<String> = serde_json::from_str(&tags_json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            4,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        )
    })?;
    Ok(MemoryEntry {
        id: r.get(0)?,
        bot_slug: r.get(1)?,
        source: r.get(2)?,
        content: r.get(3)?,
        tags,
        normalized_key: r.get(5)?,
        created_at: r.get(6)?,
    })
}

fn prune_channel_events_in_conn(
    conn: &Connection,
    channel_name: &str,
    max_events: usize,
) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM channel_events
         WHERE channel_name = ?1
           AND rowid NOT IN (
               SELECT rowid FROM channel_events
               WHERE channel_name = ?1
               ORDER BY created_at DESC, rowid DESC
               LIMIT ?2
           )",
        params![channel_name, max_events as i64],
    )?;
    Ok(())
}

fn map_channel_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ChannelConfig> {
    let kind_s: String = r.get(1)?;
    let kind = ChannelKind::from_str(&kind_s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            1,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        )
    })?;
    let allowed_channels_json: String = r.get(9)?;
    let allowed_users_json: String = r.get(10)?;
    let allowed_channels: Vec<String> =
        serde_json::from_str(&allowed_channels_json).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(
                9,
                rusqlite::types::Type::Text,
                Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
            )
        })?;
    let allowed_users: Vec<String> = serde_json::from_str(&allowed_users_json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(
            10,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        )
    })?;
    let require_mention_i: i32 = r.get(11)?;
    Ok(ChannelConfig {
        name: r.get(0)?,
        kind,
        bot_slug: r.get(2)?,
        room_id: r.get(3)?,
        webhook_env: r.get(4)?,
        token_env: r.get(5)?,
        signing_secret_env: r.get(6)?,
        public_key_env: r.get(7)?,
        channel_id: r.get(8)?,
        allowed_channels,
        allowed_users,
        require_mention: require_mention_i != 0,
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
    })
}

fn sanitize_router_error_code(raw: &str) -> String {
    let redacted = redact_secrets(raw).text;
    let filtered: String = redacted
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(*c, '_' | '-' | ':' | '.'))
        .take(64)
        .collect();
    if filtered.is_empty() {
        "error".to_string()
    } else {
        filtered
    }
}

fn map_router_health_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RouterHealthRow> {
    let lat: Option<i64> = r.get(5)?;
    let total_req: i64 = r.get(6)?;
    let total_fb: i64 = r.get(7)?;
    Ok(RouterHealthRow {
        provider: r.get(0)?,
        model: r.get(1)?,
        consecutive_failures: r.get(2)?,
        cooldown_until: r.get(3)?,
        last_error_code: r.get(4)?,
        last_latency_ms: lat.map(|v| v.max(0) as u64),
        total_requests: total_req.max(0) as u64,
        total_fallbacks: total_fb.max(0) as u64,
        updated_at: r.get(8)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_types::AccessMode;

    #[test]
    fn wal_savepoint_rollback_and_fts5_memory() {
        let dir =
            std::env::temp_dir().join(format!("jeo-bot-store-test-{}", random_hex(6).unwrap()));
        let ws = dir.join("workspace");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();

        let db = home.open_db().unwrap();
        assert_eq!(db.journal_mode().unwrap().to_ascii_lowercase(), "wal");

        // SAVEPOINT rollback leaves zero rows
        let res: Result<(), StoreError> = db.with_savepoint("sp_fail", |conn| {
            conn.execute(
                "INSERT INTO bot_audit_events(category, action, detail_json, created_at)
                 VALUES ('test', 'rolled-back', '{}', '2026-01-01T00:00:00Z')",
                [],
            )?;
            Err(StoreError::InvalidArg("boom".into()))
        });
        assert!(res.is_err());
        assert!(db.list_audit_events(10).unwrap().is_empty());

        // Create bot + room + stop fence
        let bot = BotConfig {
            version: 1,
            slug: "sec".into(),
            name: "Secretary".into(),
            description: "Default secretary".into(),
            access_mode: AccessMode::Readonly,
            workspace: ws.to_string_lossy().to_string(),
            model: None,
            provider: None,
            thinking: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
            paused: false,
            template_id: Some("secretary".into()),
            imported_from: None,
            created_at: now_iso(),
            updated_at: now_iso(),
        };
        home.create_bot(&bot, "Be concise.").unwrap();

        let room = db.create_room("ops", &["sec".into()], 4, 12).unwrap();
        let (msg, reserved) = db
            .post_human_message_and_reserve(&room.id, "human", "hello @sec", &["sec".into()])
            .unwrap();
        assert_eq!(reserved.len(), 1);
        assert_eq!(reserved[0].handoff.status, HandoffStatus::Queued);

        let stopped = db.stop_room(&room.id).unwrap();
        assert_eq!(stopped.stopped_through_seq, msg.sequence);
        assert_eq!(stopped.cancelled_handoffs, 1);

        // FTS5 search
        let mem = db
            .add_memory(
                "sec",
                "user",
                "Prefer morning standup summaries",
                &["schedule".into()],
            )
            .unwrap();
        let hits = db.search_memories("standup", Some("sec"), 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, mem.id);

        // Same-PID double lease denied; release allows re-acquire
        assert!(db.try_acquire_lease("test-lease", 30_000).unwrap());
        assert!(!db.try_acquire_lease("test-lease", 30_000).unwrap());
        db.release_lease("test-lease").unwrap();
        assert!(db.try_acquire_lease("test-lease", 30_000).unwrap());
        db.release_lease("test-lease").unwrap();

        // Duplicate handoff completion rejected
        let room2 = db.create_room("dup", &["sec".into()], 4, 12).unwrap();
        let (msg2, _) = db
            .post_human_message_and_reserve(&room2.id, "human", "hi @sec", &["sec".into()])
            .unwrap();
        let claimed = db
            .claim_next_handoff(&room2.id, msg2.sequence)
            .unwrap()
            .unwrap();
        let (st, _, _) = db
            .append_bot_reply_and_reserve_followups(&claimed, "done", false, &[])
            .unwrap();
        assert_eq!(st, HandoffStatus::Done);
        assert!(db
            .append_bot_reply_and_reserve_followups(&claimed, "dup", false, &[])
            .is_err());

        // Corrupt .forgotten.json is propagated instead of silently wiped (fail closed)
        let fg_path = home.bot_dir("sec").join("memory").join(".forgotten.json");
        fs::write(&fg_path, "{not-valid-json").unwrap();
        assert!(home.record_forgotten_tombstone("sec", "k").is_err());
        assert!(home.count_active_tombstones("sec").is_err());
        assert!(home.is_recently_forgotten("sec", "k").is_err());

        // Korean particle stripping shared with FTS5 Recall search
        let ko_mem = db
            .add_memory("sec", "user", "제품 출시일 확정", &[])
            .unwrap();
        let ko_hits = db
            .search_memories_recall("출시일을 알려줘", "sec", 5)
            .unwrap();
        assert_eq!(ko_hits.len(), 1);
        assert_eq!(ko_hits[0].id, ko_mem.id);

        // Room stop while handoff is running returns CancelledByStop gracefully (no late reply)
        let room3 = db.create_room("stop-mid", &["sec".into()], 4, 12).unwrap();
        let (msg3, _) = db
            .post_human_message_and_reserve(&room3.id, "human", "work @sec", &["sec".into()])
            .unwrap();
        let running = db
            .claim_next_handoff(&room3.id, msg3.sequence)
            .unwrap()
            .unwrap();
        assert_eq!(running.status, HandoffStatus::Running);
        let stopped3 = db.stop_room(&room3.id).unwrap();
        assert_eq!(stopped3.cancelled_handoffs, 1);
        let (st3, late_msg, late_res) = db
            .append_bot_reply_and_reserve_followups(&running, "too late", false, &[])
            .unwrap();
        assert_eq!(st3, HandoffStatus::CancelledByStop);
        assert!(late_msg.is_none());
        assert!(late_res.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn channels_migration_crud_dedupe_cursor_and_remove_bot_guard() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-store-ch-{}", random_hex(6).unwrap()));
        let ws = dir.join("workspace");
        fs::create_dir_all(&ws).unwrap();
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();

        let bot = BotConfig {
            version: 1,
            slug: "ops".into(),
            name: "Ops".into(),
            description: "".into(),
            access_mode: AccessMode::Readonly,
            workspace: ws.to_string_lossy().to_string(),
            model: None,
            provider: None,
            thinking: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
            paused: false,
            template_id: Some("secretary".into()),
            imported_from: None,
            created_at: now_iso(),
            updated_at: now_iso(),
        };
        home.create_bot(&bot, "Ops bot").unwrap();
        let db = home.open_db().unwrap();

        // Raw secret rejected at store boundary
        let bad = ChannelConfig {
            name: "bad-ch".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: None,
            token_env: Some("xoxb-raw-secret".into()),
            signing_secret_env: None,
            public_key_env: None,
            channel_id: None,
            allowed_channels: vec![],
            allowed_users: vec![],
            require_mention: true,
            created_at: String::new(),
            updated_at: String::new(),
        };
        assert!(matches!(
            db.add_channel(&bad),
            Err(StoreError::ChannelPolicy(_))
        ));

        let ch = ChannelConfig {
            name: "ops-slack".into(),
            kind: ChannelKind::Slack,
            bot_slug: "ops".into(),
            room_id: None,
            webhook_env: Some("SLACK_WEBHOOK_URL".into()),
            token_env: Some("SLACK_BOT_TOKEN".into()),
            signing_secret_env: Some("SLACK_SIGNING_SECRET".into()),
            public_key_env: None,
            channel_id: Some("C01234567".into()),
            allowed_channels: vec!["C01234567".into()],
            allowed_users: vec!["U01234567".into()],
            require_mention: true,
            created_at: String::new(),
            updated_at: String::new(),
        };
        db.add_channel(&ch).unwrap();
        assert!(matches!(
            db.add_channel(&ch),
            Err(StoreError::ChannelExists(_))
        ));
        assert_eq!(db.get_channel("ops-slack").unwrap().bot_slug, "ops");
        assert_eq!(db.list_channels(Some(ChannelKind::Slack)).unwrap().len(), 1);
        assert_eq!(
            db.list_channels(Some(ChannelKind::Discord)).unwrap().len(),
            0
        );

        // Dedupe + bounded pruning
        assert!(db
            .record_channel_event_if_new("ops-slack", "ev-1", 2)
            .unwrap());
        assert!(!db
            .record_channel_event_if_new("ops-slack", "ev-1", 2)
            .unwrap());
        assert!(db
            .record_channel_event_if_new("ops-slack", "ev-2", 2)
            .unwrap());
        assert!(db
            .record_event_and_advance_cursor("ops-slack", "ev-3", "1700000003.000100", 2)
            .unwrap());
        assert_eq!(
            db.get_channel_cursor("ops-slack").unwrap().as_deref(),
            Some("1700000003.000100")
        );
        // Oldest event (ev-1) was pruned so it can be inserted again; ev-3 stays deduped.
        assert!(!db
            .record_channel_event_if_new("ops-slack", "ev-3", 2)
            .unwrap());
        assert!(db
            .record_channel_event_if_new("ops-slack", "ev-1", 2)
            .unwrap());

        // Fail-closed remove_bot while channel still references bot
        assert!(matches!(
            home.remove_bot("ops"),
            Err(StoreError::BotReferencedByChannels { .. })
        ));
        assert!(home.load_bot("ops").is_ok());

        // Cascade delete on remove_channel allows bot removal afterward
        assert!(db.remove_channel("ops-slack").unwrap());
        assert!(!db.remove_channel("ops-slack").unwrap());
        assert!(db.get_channel_cursor("ops-slack").unwrap().is_none());

        // R2-L6 & R2-M1: dual-key atomic dedupe + event deletion for retry recovery
        db.add_channel(&ch).unwrap();
        let keys = vec!["EvA".to_string(), "slack_msg:C01234567:1700.1".to_string()];
        assert!(db
            .record_channel_events_if_all_new("ops-slack", &keys, 10)
            .unwrap());
        assert!(!db
            .record_channel_events_if_all_new(
                "ops-slack",
                &["EvB".to_string(), "slack_msg:C01234567:1700.1".to_string()],
                10,
            )
            .unwrap());
        assert!(db.has_channel_event("ops-slack", "EvA").unwrap());
        assert!(!db.has_channel_event("ops-slack", "EvB").unwrap());
        db.delete_channel_events("ops-slack", &keys).unwrap();
        assert!(db
            .record_channel_events_if_all_new("ops-slack", &keys, 10)
            .unwrap());
        db.remove_channel("ops-slack").unwrap();

        // R2-L10: store rejects Discord/Slack schedule rule with no target
        assert!(db
            .add_schedule_rule(
                "ops",
                "no-target-disc",
                ScheduleKind::Interval,
                None,
                Some(1000),
                None,
                "ping",
                DeliveryMode::Discord,
                None,
                true,
                None,
                5,
            )
            .is_err());
        assert!(db
            .add_schedule_rule(
                "ops",
                "no-target-slack",
                ScheduleKind::Interval,
                None,
                Some(1000),
                None,
                "ping",
                DeliveryMode::Slack,
                Some("   "),
                true,
                None,
                5,
            )
            .is_err());

        // R2-L11: hashed tombstones + PRAGMA secure_delete = ON remove forgotten plaintext
        let secret_fact = "FORGOTTEN_MARKER_991188 secret phrase";
        let mem = db.add_memory("ops", "user", secret_fact, &[]).unwrap();
        let (slug, norm_key) = db.forget_memory(&mem.id).unwrap().unwrap();
        home.record_forgotten_tombstone(&slug, &norm_key).unwrap();
        assert!(home.is_recently_forgotten("ops", &norm_key).unwrap());
        let fg_raw =
            fs::read_to_string(home.bot_dir("ops").join("memory").join(".forgotten.json")).unwrap();
        assert!(fg_raw.contains("sha256:"));
        assert!(!fg_raw.contains("forgotten_marker_991188"));
        assert!(!fg_raw.contains("FORGOTTEN_MARKER_991188"));
        // Drop db so any page cache flushes, then inspect raw bytes of state.db and state.db-wal
        drop(db);
        let db_bytes = fs::read(home.db_path()).unwrap();
        assert!(
            !db_bytes
                .windows(b"FORGOTTEN_MARKER_991188".len())
                .any(|w| w == b"FORGOTTEN_MARKER_991188"),
            "forgotten fact plaintext leaked in state.db raw bytes"
        );
        let wal_path = home.db_path().with_extension("db-wal");
        if wal_path.exists() {
            let wal_bytes = fs::read(&wal_path).unwrap();
            assert!(
                !wal_bytes
                    .windows(b"FORGOTTEN_MARKER_991188".len())
                    .any(|w| w == b"FORGOTTEN_MARKER_991188"),
                "forgotten fact plaintext leaked in state.db-wal raw bytes"
            );
        }
        // Backward-compatible read + migration of legacy plaintext .forgotten.json entry
        let legacy_path = home.bot_dir("ops").join("memory").join(".forgotten.json");
        let legacy_json = format!(r#"{{"legacy plain fact":{}}}"#, now_ms());
        fs::write(&legacy_path, legacy_json).unwrap();
        assert!(home
            .is_recently_forgotten("ops", "legacy plain fact")
            .unwrap());
        home.record_forgotten_tombstone("ops", "new fact").unwrap();
        let migrated_raw = fs::read_to_string(&legacy_path).unwrap();
        assert!(!migrated_raw.contains("legacy plain fact"));
        assert!(home
            .is_recently_forgotten("ops", "legacy plain fact")
            .unwrap());

        home.remove_bot("ops").unwrap();

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn router_config_persistence_health_circuit_breaker_and_audit() {
        use jeo_bot_types::{CostTier, ProviderRouteEntry, RouterProfile, RoutingStrategy};

        let dir =
            std::env::temp_dir().join(format!("jeo-bot-store-rtr-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();

        assert!(home.load_router_config().unwrap().is_none());

        let raw_cfg = RouterConfig {
            version: 1,
            strategy: RoutingStrategy::TaskAuto,
            default_profile: RouterProfile::Default,
            max_fallback_hops: 5,
            default_timeout_secs: None,
            routes: vec![ProviderRouteEntry {
                provider: "openai".into(),
                model: "gpt-4o-mini".into(),
                api_key_env: Some("sk-raw-secret-key-should-fail".into()),
                base_url: None,
                cost_tier: CostTier::Low,
                max_context_tokens: 128_000,
                priority: 20,
                enabled: true,
                cooldown_secs: 60,
                profiles: vec![RouterProfile::Default, RouterProfile::Fast],
            }],
            updated_at: String::new(),
        };
        assert!(home.save_router_config(&raw_cfg).is_err());

        let mut valid_cfg = raw_cfg;
        valid_cfg.routes[0].api_key_env = Some("OPENAI_API_KEY".into());
        let saved = home.save_router_config(&valid_cfg).unwrap();
        assert!(!saved.updated_at.is_empty());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(home.router_config_path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        let loaded = home.load_router_config().unwrap().unwrap();
        assert_eq!(loaded.routes.len(), 1);
        assert_eq!(
            loaded.routes[0].api_key_env.as_deref(),
            Some("OPENAI_API_KEY")
        );

        let db = home.open_db().unwrap();
        let f1 = db
            .record_router_failure("openai", "gpt-4o-mini", "http_429", 120, 60, false)
            .unwrap();
        assert_eq!(f1.consecutive_failures, 1);
        assert!(f1.cooldown_until.is_none());

        let f2 = db
            .record_router_failure("openai", "gpt-4o-mini", "http_503", 90, 60, true)
            .unwrap();
        assert_eq!(f2.consecutive_failures, 2);
        assert!(f2.cooldown_until.is_none());

        let f3 = db
            .record_router_failure("openai", "gpt-4o-mini", "http_500", 80, 60, false)
            .unwrap();
        assert_eq!(f3.consecutive_failures, 3);
        assert!(f3.cooldown_until.is_some());

        // Recovery clears failure streak and cooldown
        let ok = db
            .record_router_success("openai", "gpt-4o-mini", 45, true)
            .unwrap();
        assert_eq!(ok.consecutive_failures, 0);
        assert!(ok.cooldown_until.is_none());
        assert_eq!(ok.total_requests, 4);
        assert_eq!(ok.total_fallbacks, 2);

        let a1 = db
            .append_router_audit("coding", "openai", "gpt-4o-mini", 1, "ok", 45)
            .unwrap();
        assert_eq!(a1.selected_provider, "openai");
        assert_eq!(db.list_router_audit(10).unwrap().len(), 1);

        assert_eq!(db.reset_router_health(Some("openai")).unwrap(), 1);
        assert!(db.list_router_health().unwrap().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
