//! Standalone Orca-independent skills registry and opt-in managed fan-out.
//!
//! - Canonical store: `$JEO_BOT_HOME/skills/<name>/` (+ optional project `.agents/skills/<name>/`)
//! - Preserves `SKILL.toon` (`<= 1536 B` Tier-1 stub), `SKILL.md`, and 10-state `skill_lifecycle_fsm` status
//! - Bundled native `jeo-bot` skills: `git-worktree`, `orchestration`, `items`, `mcp-tools`, `sessions`
//! - Opt-in managed fan-out (`sync --targets ... --mode symlink|copy [--dry-run] [--force]` / `unsync`)
//!   tracked in `fanout-manifest.json` with backup/restore so unmanaged user skills are never clobbered.

use crate::skills::validate_skill_name;
use crate::{KgDb, KgError};
use jeo_bot_policy::{sha256_hex, SKILL_TOON_MAX_BYTES};
use jeo_bot_store::{ensure_private_dir, now_iso, write_private_file, BotHome};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const FANOUT_MANIFEST_FILENAME: &str = "fanout-manifest.json";
pub const FANOUT_BACKUP_DIRNAME: &str = ".fanout-backups";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundledStandaloneSkill {
    pub name: &'static str,
    pub description: &'static str,
    pub toon: &'static str,
    pub skill_md: &'static str,
    pub reference_cli_md: &'static str,
}

pub const BUNDLED_STANDALONE_SKILLS: [BundledStandaloneSkill; 5] = [
    BundledStandaloneSkill {
        name: "git-worktree",
        description: "Manage isolated git worktrees via jeo-bot worktree CLI",
        toon: "N:git-worktree\nD:Manage isolated git worktrees via jeo-bot worktree create, list, ps, rm, and prune.\nG:git worktree isolation branch setup\nU[3]:worktree-create,worktree-list,worktree-cleanup\nR[1]:references/cli.md\n",
        skill_md: "# git-worktree\n\nUse `jeo-bot worktree` to create, inspect, and clean up isolated Git worktrees.\n\n## Core Workflow\n1. Create a child worktree: `jeo-bot worktree create <name> --repo <dir> --placement new-child --json`\n2. Inspect active worktrees and dirty state: `jeo-bot worktree list --json`\n3. Remove finished worktrees safely: `jeo-bot worktree rm <id|name> [--delete-branch] --json`\n4. Reconcile stale metadata: `jeo-bot worktree prune --json`\n\nLoad `references/cli.md` via `jeo-bot skills get git-worktree --reference references/cli.md` for full flags.\n",
        reference_cli_md: "# git-worktree CLI Reference\n\n- `jeo-bot worktree create <name> [--repo <dir>] [--branch <b>] [--base-branch <ref>] [--placement new-child|new-top-level] [--setup skip|run] [--bot <slug>] [--json]`\n- `jeo-bot worktree list [--repo <dir>] [--json]`\n- `jeo-bot worktree ps [--repo <dir>] [--json]`\n- `jeo-bot worktree rm <id|name> [--force] [--delete-branch] [--archive-hook skip|run] [--json]`\n- `jeo-bot worktree prune [--repo <dir>] [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "orchestration",
        description: "Coordinate runs, tasks, supervised workers, and agent mail via jeo-bot orch",
        toon: "N:orchestration\nD:Coordinate runs, tasks, supervised workers, persistent sessions, and priority agent mail via jeo-bot orch.\nG:orchestration workers mail runs tasks\nU[3]:worker-dispatch,agent-mail,liveness-check\nR[1]:references/cli.md\n",
        skill_md: "# orchestration\n\nUse `jeo-bot orch` to run structured multi-agent workflows with POSIX PGID worker supervision and priority agent mail.\n\n## Core Workflow\n1. Check runtime status: `jeo-bot orch status --json`\n2. Create a run: `jeo-bot orch run create --objective \"<goal>\" --json`\n3. Start a worker (optionally inside a persistent session): `jeo-bot orch worker-start --cmd \"<cmd>\" [--session <session_id>] --json`\n4. Send mail directly to a bot, `@all`, `@idle`, `@worktree:<id>`, or `session:<id>`.\n5. Inspect 3-verdict liveness (`live`, `exited`, `unverifiable`) before retrying or stopping.\n\nLoad `references/cli.md` via `jeo-bot skills get orchestration --reference references/cli.md`.\n",
        reference_cli_md: "# orchestration CLI Reference\n\n- `jeo-bot orch status [--json]`\n- `jeo-bot orch run create --objective <text> [--bot <slug>] [--json]`\n- `jeo-bot orch worker-start --cmd <shell-cmd> [--run <id>] [--task <id>] [--session <session_id>] [--worktree <sel>] [--item <id>] [--wait] [--json]`\n- `jeo-bot orch worker-list [--run <id>] [--json]`\n- `jeo-bot orch worker-status <dispatch_id> [--json]`\n- `jeo-bot orch worker-stop <dispatch_id> [--json]`\n- `jeo-bot orch send --to <addr|session:<id>> --subject <subj> --body <body> [--priority normal|high|urgent] [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "items",
        description: "Track planned/working/waiting/needs-you work items and decision cards",
        toon: "N:items\nD:Track work items, optimistic version locks, waiting check-backs, and multi-question needs-you decision cards via jeo-bot item.\nG:items inbox decisions waiting close-guard\nU[3]:item-create,decision-card,close-guard\nR[1]:references/cli.md\n",
        skill_md: "# items\n\nUse `jeo-bot item` to manage work items across `planned`, `working`, `waiting`, `needs_you`, `done`, and `canceled`.\n\n## Core Workflow\n1. Create an item: `jeo-bot item add --bot <slug> --title \"<title>\" --json`\n2. Ask owner decisions: `jeo-bot item set <id> --status needs-you --ask \"Deploy?\" --option \"Yes\" --option \"No\" --recommended 1 --expected-version <v>`\n3. Answer questions: `jeo-bot item answer <id> --question <qid> --choice 1`\n4. Close safely (blocked when active workers, pending waits, or open PRs remain unless `--force --reason`).\n\nLoad `references/cli.md` via `jeo-bot skills get items --reference references/cli.md`.\n",
        reference_cli_md: "# items CLI Reference\n\n- `jeo-bot item add --bot <slug> --title <text> [--status planned|working] [--json]`\n- `jeo-bot item list [--bot <slug>] [--status <s>] [--json]`\n- `jeo-bot item show <id> [--json]`\n- `jeo-bot item set <id> [--status <s>] [--expected-version <n>] [--ask <q?> --option <o> --recommended <1-based>] [--json]`\n- `jeo-bot item comment <id> --text <msg> [--json]`\n- `jeo-bot item answer <id> --question <qid> [--choice <1-based>] [--text <reply>] [--json]`\n- `jeo-bot item done <id> [--force --reason <r>] [--json]`\n- `jeo-bot item cancel <id> [--force --reason <r>] [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "mcp-tools",
        description: "Serve jeo-bot MCP tools and manage dynamic per-bot MCP connections with secret relay",
        toon: "N:mcp-tools\nD:Run jeo-bot MCP server over stdio or loopback HTTP and manage dynamic per-bot MCP tools with keychain OAuth secret relay.\nG:mcp tools server relay keychain\nU[3]:mcp-serve,bot-tools,secret-relay\nR[1]:references/cli.md\n",
        skill_md: "# mcp-tools\n\nUse `jeo-bot mcp serve` to expose `jeo-bot` state safely to external agents, and `jeo-bot bot tools` to manage per-bot MCP tool servers with SHA-256 schema pinning and origin-bound secret relay.\n\n## Core Workflow\n1. Serve over stdio: `jeo-bot mcp serve --stdio`\n2. Serve read-only loopback HTTP: `jeo-bot mcp serve --http 127.0.0.1:7890 --token-env MCP_TOKEN`\n3. Register a tool server: `jeo-bot bot tools add <name> --bot <slug> --url <https://...> --json`\n4. Connect and pin tool schemas: `jeo-bot bot tools connect <name> --bot <slug> [--json]`\n5. Revoke relay tokens immediately: `jeo-bot bot tools revoke <name> --bot <slug> --json`\n\nLoad `references/cli.md` via `jeo-bot skills get mcp-tools --reference references/cli.md`.\n",
        reference_cli_md: "# mcp-tools CLI Reference\n\n- `jeo-bot mcp serve --stdio [--allow-writes]`\n- `jeo-bot mcp serve --http 127.0.0.1:<port> (--token <tok> | --token-env <VAR>) [--allow-writes]`\n- `jeo-bot bot tools list [--bot <slug>] [--json]`\n- `jeo-bot bot tools add <name> --bot <slug> (--url <url> | --cmd <cmd> [--arg <a>]) [--json]`\n- `jeo-bot bot tools connect <name> --bot <slug> [--secret-env <VAR>] [--repin] [--json]`\n- `jeo-bot bot tools rm <name> --bot <slug> [--json]`\n- `jeo-bot bot tools revoke <name> --bot <slug> [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "sessions",
        description: "Run persistent multi-turn provider sessions with resume, fork, and compact",
        toon: "N:sessions\nD:Manage persistent stateful multi-turn provider sessions across CLI, ACP, and API/local providers with fork and pinned-invariant compaction.\nG:sessions multi-turn resume fork compact\nU[3]:session-start,session-send,session-compact\nR[1]:references/cli.md\n",
        skill_md: "# sessions\n\nUse `jeo-bot session` to run continuous multi-turn conversations inside the same persistent session bound to a bot, provider, model, account, and worktree.\n\n## Core Workflow\n1. Target a bot at any provider: `jeo-bot bot set-provider <bot> --provider <p> [--model <m>] [--account <a>]`\n2. Start a session: `jeo-bot session start --bot <slug> [--provider <p>] [--worktree <path>] --json`\n3. Continue multi-turn work in the same session: `jeo-bot session send <session_id> --prompt \"<msg>\" --json`\n4. Fork or compact safely: `jeo-bot session fork <session_id>` / `jeo-bot session compact <session_id> --keep 4`\n5. Stop cleanly: `jeo-bot session stop <session_id>`\n\nLoad `references/cli.md` via `jeo-bot skills get sessions --reference references/cli.md`.\n",
        reference_cli_md: "# sessions CLI Reference\n\n- `jeo-bot session list [--bot <slug>] [--state active|paused|compacted|stopped] [--json]`\n- `jeo-bot session start --bot <slug> [--provider <p>] [--model <m>] [--account <a>] [--worktree <path>] [--prompt <text> | --prompt-file <path>] [--json]`\n- `jeo-bot session send <session_id> (--prompt <text> | --prompt-file <path>) [--pinned] [--dry-run] [--json]`\n- `jeo-bot session show <session_id> [--json]`\n- `jeo-bot session resume <session_id> [--json]`\n- `jeo-bot session fork <session_id> [--prompt <text>] [--json]`\n- `jeo-bot session compact <session_id> [--keep <n>] [--json]`\n- `jeo-bot session stop <session_id> [--json]`\n",
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FanoutMode {
    Symlink,
    Copy,
}

impl FanoutMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Symlink => "symlink",
            Self::Copy => "copy",
        }
    }
}

impl std::str::FromStr for FanoutMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "symlink" | "link" => Ok(Self::Symlink),
            "copy" => Ok(Self::Copy),
            other => Err(format!(
                "invalid fanout mode '{other}' (expected: symlink, copy)"
            )),
        }
    }
}

/// Supported managed fan-out target agent directories (relative to `$HOME` or project root).
pub fn resolve_fanout_target_rel_dir(target: &str) -> Result<&'static str, KgError> {
    match target.trim().to_ascii_lowercase().as_str() {
        "agents" => Ok(".agents/skills"),
        "claude" => Ok(".claude/skills"),
        "codex" => Ok(".codex/skills"),
        "agy" | "antigravity" => Ok(".gemini/config/skills"),
        "cursor" => Ok(".cursor/skills"),
        "gemini" => Ok(".gemini/skills"),
        "opencode" => Ok(".opencode/skills"),
        "pi" => Ok(".pi/agent/skills"),
        "jeo" => Ok(".jeo/skills"),
        other => Err(KgError::InvalidArg(format!(
            "unsupported fanout target '{other}' (supported: agents, claude, codex, agy, cursor, gemini, opencode, pi, jeo)"
        ))),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandaloneSkillSummary {
    pub name: String,
    pub description: String,
    pub source: String,
    pub has_toon: bool,
    pub has_skill_md: bool,
    pub toon_bytes: usize,
    pub lifecycle_state: Option<String>,
    pub references: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandaloneSkillDetail {
    pub name: String,
    pub source: String,
    pub reference: Option<String>,
    pub content: String,
    pub toon: Option<String>,
    pub sha256: String,
    pub lifecycle_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanoutPlacement {
    pub skill_name: String,
    pub target: String,
    pub mode: FanoutMode,
    pub dest_path: String,
    pub source_path: String,
    pub backup_path: Option<String>,
    pub placed_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanoutManifest {
    pub version: u32,
    #[serde(default)]
    pub placements: Vec<FanoutPlacement>,
    pub updated_at: String,
}

impl Default for FanoutManifest {
    fn default() -> Self {
        Self {
            version: 1,
            placements: Vec::new(),
            updated_at: now_iso(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct FanoutSyncOptions {
    pub targets: Vec<String>,
    pub mode: FanoutMode,
    pub dry_run: bool,
    pub force: bool,
    pub target_root: Option<PathBuf>,
    pub project_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanoutSyncReport {
    pub dry_run: bool,
    pub mode: String,
    pub targets: Vec<String>,
    pub synced: Vec<String>,
    pub skipped_unmanaged: Vec<String>,
    pub backed_up: Vec<String>,
    pub manifest_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanoutUnsyncReport {
    pub removed: Vec<String>,
    pub restored: Vec<String>,
    pub skipped_missing: Vec<String>,
}

/// Materializes the 5 bundled standalone `jeo-bot` skills into `$JEO_BOT_HOME/skills/`
/// without overwriting any existing user-edited skill directories.
pub fn ensure_bundled_standalone_skills(home: &BotHome) -> Result<Vec<String>, KgError> {
    let root = home.skills_dir();
    ensure_private_dir(&root)?;
    let mut created = Vec::new();
    for skill in &BUNDLED_STANDALONE_SKILLS {
        if skill.toon.len() > SKILL_TOON_MAX_BYTES as usize {
            return Err(KgError::PolicyRejected(format!(
                "bundled skill '{}' SKILL.toon exceeds {SKILL_TOON_MAX_BYTES} bytes",
                skill.name
            )));
        }
        let sdir = root.join(skill.name);
        if sdir.exists() {
            continue;
        }
        let refs = sdir.join("references");
        ensure_private_dir(&refs)?;
        write_private_file(&sdir.join("SKILL.toon"), skill.toon.as_bytes())?;
        write_private_file(&sdir.join("SKILL.md"), skill.skill_md.as_bytes())?;
        write_private_file(&refs.join("cli.md"), skill.reference_cli_md.as_bytes())?;
        created.push(skill.name.to_string());
    }
    Ok(created)
}

fn validate_safe_relative_ref(skill_root: &Path, rel: &str) -> Result<PathBuf, KgError> {
    if rel.trim().is_empty() || rel.contains('\0') || rel.contains('\\') {
        return Err(KgError::PolicyRejected(format!(
            "invalid reference path '{rel}'"
        )));
    }
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return Err(KgError::PolicyRejected(format!(
            "absolute reference path rejected: '{rel}'"
        )));
    }
    for comp in rel_path.components() {
        match comp {
            Component::Normal(_) => {}
            Component::ParentDir => {
                return Err(KgError::PolicyRejected(format!(
                    "path traversal '..' rejected in reference '{rel}'"
                )));
            }
            _ => {
                return Err(KgError::PolicyRejected(format!(
                    "non-normalized segment rejected in reference '{rel}'"
                )));
            }
        }
    }
    let root_meta = fs::symlink_metadata(skill_root)?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err(KgError::PolicyRejected(
            "skill directory must be a real directory (symlinks rejected)".into(),
        ));
    }
    let canon_root = fs::canonicalize(skill_root)?;
    let mut cur = canon_root.clone();
    for comp in rel_path.components() {
        if let Component::Normal(seg) = comp {
            cur.push(seg);
            let meta = fs::symlink_metadata(&cur).map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    KgError::NotFound(format!("skill reference '{rel}' not found"))
                } else {
                    KgError::Io(e)
                }
            })?;
            if meta.file_type().is_symlink() {
                return Err(KgError::PolicyRejected(format!(
                    "symlink escape rejected in reference '{rel}'"
                )));
            }
        }
    }
    let canon_target = fs::canonicalize(&cur)?;
    if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
        return Err(KgError::PolicyRejected(format!(
            "reference '{rel}' escapes skill root or is not a regular file"
        )));
    }
    Ok(canon_target)
}

fn collect_references(skill_dir: &Path) -> Vec<String> {
    let refs_dir = skill_dir.join("references");
    if !refs_dir.is_dir() {
        return Vec::new();
    }
    let Ok(meta) = fs::symlink_metadata(&refs_dir) else {
        return Vec::new();
    };
    if meta.file_type().is_symlink() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(&refs_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if let Ok(m) = fs::symlink_metadata(&p) {
                if m.is_file() && !m.file_type().is_symlink() {
                    if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                        out.push(format!("references/{fname}"));
                    }
                }
            }
        }
    }
    out.sort();
    out
}

fn parse_toon_desc(toon: &str) -> Option<String> {
    for line in toon.lines() {
        if let Some(d) = line.strip_prefix("D:") {
            let trimmed = d.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn extract_skill_desc(skill_dir: &Path) -> String {
    if let Ok(toon) = fs::read_to_string(skill_dir.join("SKILL.toon")) {
        if let Some(d) = parse_toon_desc(&toon) {
            return d;
        }
    }
    if let Ok(md) = fs::read_to_string(skill_dir.join("SKILL.md")) {
        for line in md.lines() {
            let t = line.trim();
            if !t.is_empty() && !t.starts_with('#') && t != "---" {
                return t.chars().take(160).collect();
            }
        }
    }
    String::new()
}

fn candidate_skill_roots(
    home: &BotHome,
    project_dir: Option<&Path>,
) -> Vec<(&'static str, PathBuf)> {
    let mut roots = vec![("canonical", home.skills_dir())];
    if let Some(proj) = project_dir {
        roots.push(("project", proj.join(".agents").join("skills")));
    }
    roots
}

fn load_lifecycle_states(home: &BotHome, bot_slug: Option<&str>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let kg_path = home.kg_db_path();
    if !kg_path.exists() {
        return map;
    }
    if let Ok(kg) = KgDb::open(&kg_path) {
        if let Ok(skills) = kg.list_skills(bot_slug) {
            for s in skills {
                map.insert(s.name, s.state);
            }
        }
    }
    map
}

pub fn list_standalone_skills(
    home: &BotHome,
    project_dir: Option<&Path>,
    bot_slug: Option<&str>,
) -> Result<Vec<StandaloneSkillSummary>, KgError> {
    let _ = ensure_bundled_standalone_skills(home)?;
    let states = load_lifecycle_states(home, bot_slug);
    let mut seen: BTreeMap<String, StandaloneSkillSummary> = BTreeMap::new();

    for (source, root) in candidate_skill_roots(home, project_dir) {
        if !root.is_dir() {
            continue;
        }
        let Ok(rm) = fs::symlink_metadata(&root) else {
            continue;
        };
        if rm.file_type().is_symlink() {
            continue;
        }
        let Ok(rd) = fs::read_dir(&root) else {
            continue;
        };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || validate_skill_name(&name).is_err() {
                continue;
            }
            let sdir = entry.path();
            let Ok(meta) = fs::symlink_metadata(&sdir) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_dir() {
                continue;
            }
            let toon_path = sdir.join("SKILL.toon");
            let md_path = sdir.join("SKILL.md");
            let has_toon = toon_path.is_file()
                && fs::symlink_metadata(&toon_path)
                    .map(|m| !m.file_type().is_symlink())
                    .unwrap_or(false);
            let has_skill_md = md_path.is_file()
                && fs::symlink_metadata(&md_path)
                    .map(|m| !m.file_type().is_symlink())
                    .unwrap_or(false);
            if !has_toon && !has_skill_md {
                continue;
            }
            let toon_bytes = if has_toon {
                fs::metadata(&toon_path)
                    .map(|m| m.len() as usize)
                    .unwrap_or(0)
            } else {
                0
            };
            seen.insert(
                name.clone(),
                StandaloneSkillSummary {
                    description: extract_skill_desc(&sdir),
                    source: source.to_string(),
                    has_toon,
                    has_skill_md,
                    toon_bytes,
                    lifecycle_state: states.get(&name).cloned(),
                    references: collect_references(&sdir),
                    name,
                },
            );
        }
    }

    Ok(seen.into_values().collect())
}

pub fn get_standalone_skill(
    home: &BotHome,
    project_dir: Option<&Path>,
    name: &str,
    reference: Option<&str>,
) -> Result<StandaloneSkillDetail, KgError> {
    validate_skill_name(name)?;
    let _ = ensure_bundled_standalone_skills(home)?;
    let states = load_lifecycle_states(home, None);

    // Project overrides canonical if present
    let mut roots = candidate_skill_roots(home, project_dir);
    roots.reverse();

    for (source, root) in roots {
        if !root.is_dir() {
            continue;
        }
        let Ok(rm) = fs::symlink_metadata(&root) else {
            continue;
        };
        if rm.file_type().is_symlink() {
            continue;
        }
        let sdir = root.join(name);
        if !sdir.exists() {
            continue;
        }
        let sm = fs::symlink_metadata(&sdir)?;
        if sm.file_type().is_symlink() || !sm.is_dir() {
            return Err(KgError::PolicyRejected(format!(
                "skill '{name}' path must be a real directory (symlinks rejected)"
            )));
        }
        let target_rel = reference.unwrap_or("SKILL.md");
        let file_path = validate_safe_relative_ref(&sdir, target_rel)?;
        let content = fs::read_to_string(&file_path)?;
        let toon = fs::read_to_string(sdir.join("SKILL.toon")).ok();
        let digest = sha256_hex(content.as_bytes());
        return Ok(StandaloneSkillDetail {
            name: name.to_string(),
            source: source.to_string(),
            reference: reference.map(str::to_string),
            content,
            toon,
            sha256: digest,
            lifecycle_state: states.get(name).cloned(),
        });
    }

    Err(KgError::NotFound(format!(
        "standalone skill '{name}' not found"
    )))
}

fn manifest_path(home: &BotHome) -> PathBuf {
    home.skills_dir().join(FANOUT_MANIFEST_FILENAME)
}

pub fn load_fanout_manifest(home: &BotHome) -> Result<FanoutManifest, KgError> {
    let path = manifest_path(home);
    if !path.exists() {
        return Ok(FanoutManifest::default());
    }
    let meta = fs::symlink_metadata(&path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(KgError::PolicyRejected(
            "fanout-manifest.json must be a regular file".into(),
        ));
    }
    let raw = fs::read_to_string(&path)?;
    Ok(serde_json::from_str(&raw)?)
}

fn save_fanout_manifest(home: &BotHome, manifest: &FanoutManifest) -> Result<(), KgError> {
    ensure_private_dir(&home.skills_dir())?;
    let bytes = serde_json::to_vec_pretty(manifest)?;
    write_private_file(&manifest_path(home), &bytes)?;
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), KgError> {
    ensure_private_dir(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let sp = entry.path();
        let meta = fs::symlink_metadata(&sp)?;
        if meta.file_type().is_symlink() {
            return Err(KgError::PolicyRejected(format!(
                "refusing to copy symlink inside skill tree: '{}'",
                sp.display()
            )));
        }
        let dp = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_recursive(&sp, &dp)?;
        } else if meta.is_file() {
            fs::copy(&sp, &dp)?;
        }
    }
    Ok(())
}

fn remove_path_any(path: &Path) -> Result<(), KgError> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() || meta.is_file() {
        fs::remove_file(path)?;
    } else if meta.is_dir() {
        fs::remove_dir_all(path)?;
    }
    Ok(())
}

pub fn sync_standalone_skills(
    home: &BotHome,
    opts: &FanoutSyncOptions,
) -> Result<FanoutSyncReport, KgError> {
    let _ = ensure_bundled_standalone_skills(home)?;
    let skills = list_standalone_skills(home, opts.project_dir.as_deref(), None)?;
    let base_root = if let Some(ref r) = opts.target_root {
        r.clone()
    } else {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .ok_or_else(|| KgError::InvalidArg("HOME is not set for skills sync".into()))?
    };

    let mut manifest = load_fanout_manifest(home)?;
    let existing_managed: BTreeSet<String> = manifest
        .placements
        .iter()
        .map(|p| p.dest_path.clone())
        .collect();
    let backup_root = home.skills_dir().join(FANOUT_BACKUP_DIRNAME);

    let mut synced = Vec::new();
    let mut skipped_unmanaged = Vec::new();
    let mut backed_up = Vec::new();

    for target in &opts.targets {
        let rel_dir = resolve_fanout_target_rel_dir(target)?;
        let target_dir = base_root.join(rel_dir);
        if !opts.dry_run {
            ensure_private_dir(&target_dir)?;
        }
        for skill in &skills {
            let src_dir = if skill.source == "project" {
                opts.project_dir
                    .as_deref()
                    .map(|p| p.join(".agents").join("skills").join(&skill.name))
                    .unwrap_or_else(|| home.skills_dir().join(&skill.name))
            } else {
                home.skills_dir().join(&skill.name)
            };
            let dest = target_dir.join(&skill.name);
            let dest_str = dest.to_string_lossy().to_string();
            let exists = fs::symlink_metadata(&dest).is_ok();
            let is_managed = existing_managed.contains(&dest_str);

            if exists && !is_managed && !opts.force {
                skipped_unmanaged.push(dest_str);
                continue;
            }

            let mut backup_path_opt: Option<String> = None;
            if !opts.dry_run {
                if exists && !is_managed && opts.force {
                    let bdir = backup_root
                        .join(format!("{target}-{}", skill.name))
                        .join(&sha256_hex(dest_str.as_bytes())[..12]);
                    remove_path_any(&bdir)?;
                    if let Some(parent) = bdir.parent() {
                        ensure_private_dir(parent)?;
                    }
                    let meta = fs::symlink_metadata(&dest)?;
                    if meta.is_dir() && !meta.file_type().is_symlink() {
                        copy_dir_recursive(&dest, &bdir)?;
                    } else if meta.is_file() {
                        fs::copy(&dest, &bdir)?;
                    }
                    backup_path_opt = Some(bdir.to_string_lossy().to_string());
                    backed_up.push(bdir.to_string_lossy().to_string());
                } else if is_managed {
                    backup_path_opt = manifest
                        .placements
                        .iter()
                        .find(|p| p.dest_path == dest_str)
                        .and_then(|p| p.backup_path.clone());
                }

                remove_path_any(&dest)?;
                match opts.mode {
                    FanoutMode::Symlink => {
                        #[cfg(unix)]
                        {
                            std::os::unix::fs::symlink(&src_dir, &dest)?;
                        }
                        #[cfg(not(unix))]
                        {
                            copy_dir_recursive(&src_dir, &dest)?;
                        }
                    }
                    FanoutMode::Copy => {
                        copy_dir_recursive(&src_dir, &dest)?;
                    }
                }
                manifest.placements.retain(|p| p.dest_path != dest_str);
                manifest.placements.push(FanoutPlacement {
                    skill_name: skill.name.clone(),
                    target: target.clone(),
                    mode: opts.mode,
                    dest_path: dest_str.clone(),
                    source_path: src_dir.to_string_lossy().to_string(),
                    backup_path: backup_path_opt,
                    placed_at: now_iso(),
                });
            }
            synced.push(dest_str);
        }
    }

    if !opts.dry_run {
        manifest.updated_at = now_iso();
        save_fanout_manifest(home, &manifest)?;
    }

    Ok(FanoutSyncReport {
        dry_run: opts.dry_run,
        mode: opts.mode.as_str().to_string(),
        targets: opts.targets.clone(),
        synced,
        skipped_unmanaged,
        backed_up,
        manifest_path: manifest_path(home).to_string_lossy().to_string(),
    })
}

pub fn unsync_standalone_skills(
    home: &BotHome,
    targets_filter: Option<&[String]>,
) -> Result<FanoutUnsyncReport, KgError> {
    let mut manifest = load_fanout_manifest(home)?;
    let mut kept = Vec::new();
    let mut removed = Vec::new();
    let mut restored = Vec::new();
    let mut skipped_missing = Vec::new();

    for p in manifest.placements.drain(..) {
        if let Some(filter) = targets_filter {
            if !filter.iter().any(|t| t == &p.target) {
                kept.push(p);
                continue;
            }
        }
        let dest = Path::new(&p.dest_path);
        if fs::symlink_metadata(dest).is_ok() {
            remove_path_any(dest)?;
            removed.push(p.dest_path.clone());
        } else {
            skipped_missing.push(p.dest_path.clone());
        }
        if let Some(ref bpath_s) = p.backup_path {
            let bpath = Path::new(bpath_s);
            if bpath.exists() {
                if let Some(parent) = dest.parent() {
                    ensure_private_dir(parent)?;
                }
                if bpath.is_dir() {
                    copy_dir_recursive(bpath, dest)?;
                } else {
                    fs::copy(bpath, dest)?;
                }
                let _ = remove_path_any(bpath);
                restored.push(p.dest_path);
            }
        }
    }

    manifest.placements = kept;
    manifest.updated_at = now_iso();
    save_fanout_manifest(home, &manifest)?;

    Ok(FanoutUnsyncReport {
        removed,
        restored,
        skipped_missing,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_store::random_hex;

    fn tmp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("jeo-skills-{tag}-{}", random_hex(5).unwrap()));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn bundled_skills_have_zero_orca_refs_and_compact_toon() {
        for s in &BUNDLED_STANDALONE_SKILLS {
            assert!(
                s.toon.len() <= SKILL_TOON_MAX_BYTES as usize,
                "{} toon too large",
                s.name
            );
            for (label, text) in [
                ("description", s.description),
                ("toon", s.toon),
                ("skill_md", s.skill_md),
                ("cli_md", s.reference_cli_md),
            ] {
                assert!(
                    !text.to_ascii_lowercase().contains("orca"),
                    "bundled skill '{}' {label} contains forbidden 'orca' reference",
                    s.name
                );
            }
        }
    }

    #[test]
    fn get_rejects_traversal_and_symlink_escape() {
        let base = tmp_dir("escape");
        let home = BotHome::new(base.join("bot-home"));
        home.init().unwrap();
        let _ = ensure_bundled_standalone_skills(&home).unwrap();

        let ok =
            get_standalone_skill(&home, None, "git-worktree", Some("references/cli.md")).unwrap();
        assert!(ok.content.contains("jeo-bot worktree create"));

        assert!(
            get_standalone_skill(&home, None, "git-worktree", Some("../items/SKILL.md")).is_err()
        );
        assert!(get_standalone_skill(&home, None, "git-worktree", Some("/etc/passwd")).is_err());
        assert!(get_standalone_skill(&home, None, "../etc", None).is_err());

        #[cfg(unix)]
        {
            let secret = base.join("outside.txt");
            fs::write(&secret, "SECRET").unwrap();
            let link = home
                .skills_dir()
                .join("git-worktree")
                .join("references")
                .join("evil.md");
            std::os::unix::fs::symlink(&secret, &link).unwrap();
            assert!(
                get_standalone_skill(&home, None, "git-worktree", Some("references/evil.md"))
                    .is_err()
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn sync_copy_symlink_preserves_unmanaged_and_force_backup_restores_on_unsync() {
        let base = tmp_dir("fanout");
        let home = BotHome::new(base.join("bot-home"));
        let fake_user_home = base.join("user-home");
        home.init().unwrap();
        fs::create_dir_all(&fake_user_home).unwrap();

        // Pre-seed unmanaged user skill at .claude/skills/items
        let unmanaged = fake_user_home.join(".claude").join("skills").join("items");
        fs::create_dir_all(&unmanaged).unwrap();
        fs::write(unmanaged.join("SKILL.md"), "USER_CUSTOM_ITEMS").unwrap();

        // Dry-run does not write
        let dry = sync_standalone_skills(
            &home,
            &FanoutSyncOptions {
                targets: vec!["claude".into()],
                mode: FanoutMode::Copy,
                dry_run: true,
                force: false,
                target_root: Some(fake_user_home.clone()),
                project_dir: None,
            },
        )
        .unwrap();
        assert!(dry.dry_run);
        assert_eq!(dry.skipped_unmanaged.len(), 1);
        assert!(!fake_user_home.join(".claude/skills/git-worktree").exists());

        // Real copy skips unmanaged
        let rep = sync_standalone_skills(
            &home,
            &FanoutSyncOptions {
                targets: vec!["claude".into()],
                mode: FanoutMode::Copy,
                dry_run: false,
                force: false,
                target_root: Some(fake_user_home.clone()),
                project_dir: None,
            },
        )
        .unwrap();
        assert_eq!(rep.synced.len(), 4);
        assert_eq!(rep.skipped_unmanaged.len(), 1);
        assert_eq!(
            fs::read_to_string(unmanaged.join("SKILL.md")).unwrap(),
            "USER_CUSTOM_ITEMS"
        );

        // Force backs up unmanaged and replaces it
        let forced = sync_standalone_skills(
            &home,
            &FanoutSyncOptions {
                targets: vec!["claude".into()],
                mode: FanoutMode::Symlink,
                dry_run: false,
                force: true,
                target_root: Some(fake_user_home.clone()),
                project_dir: None,
            },
        )
        .unwrap();
        assert_eq!(forced.backed_up.len(), 1);
        assert!(fs::read_to_string(unmanaged.join("SKILL.md"))
            .unwrap()
            .contains("jeo-bot item"));

        // Unsync removes managed placements and restores original unmanaged skill
        let unsync = unsync_standalone_skills(&home, None).unwrap();
        assert_eq!(unsync.removed.len(), 5);
        assert_eq!(unsync.restored.len(), 1);
        assert_eq!(
            fs::read_to_string(unmanaged.join("SKILL.md")).unwrap(),
            "USER_CUSTOM_ITEMS"
        );
        assert!(!fake_user_home.join(".claude/skills/git-worktree").exists());

        let _ = fs::remove_dir_all(&base);
    }
}
