//! Hosted team API: team settings, the roster overview, starter templates and the lifecycle
//! of delegation runs. Nothing here waits for a model. `start_team_run` only stores a run in
//! state `planning`; the coordinator moves it forward through `advance_team_run`.

use crate::team_routing::simple_health;
use crate::{BotOrchestrator, BotsError, CreateBotParams};
use jeo_bot_policy::{can_dispatch_in_session, validate_team_config};
use jeo_bot_store::{ensure_private_dir, NewDelegationInput, StoreError};
pub use jeo_bot_types::TeamWorkerOverview;
use jeo_bot_types::{
    team_template, AccessMode, BotConfig, DelegationOrigin, DelegationRun, DelegationState,
    GateDecision, RequestShape, RouteReason, TeamConfigFile, TeamTemplate, TeamWorker, WorkerScore,
    BOT_AVATAR_IDS,
};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The template that becomes the host when the team has none.
const HOST_TEMPLATE_ID: &str = "jeo";

#[derive(Debug, Clone)]
pub struct StartRunParams {
    pub request: String,
    /// An active chat session of the host bot, if the run belongs to one.
    pub session_id: Option<String>,
    pub origin: DelegationOrigin,
    pub dry_run: bool,
    /// Canned model replies for tests and demos; kept with the run.
    pub mock_replies: BTreeMap<String, String>,
    /// What `decide_team_gate` said about a chat message; `None` = the owner asked for the
    /// team.
    pub gate: Option<GateDecision>,
}

/// What one `advance_team_run` step did.
#[allow(dead_code)] // Constructed and matched by the coordinator, which is not wired up yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AdvanceOutcome {
    /// Nothing to do until a task finishes or the owner acts.
    Idle,
    /// The run moved; another step may be possible right away.
    Advanced,
    /// The run is in a terminal state.
    Finished,
}

impl BotOrchestrator {
    /// The saved team settings, or the defaults when `team.json` does not exist.
    pub fn team_config(&self) -> Result<TeamConfigFile, BotsError> {
        Ok(self.home.load_team_config()?.unwrap_or_default())
    }

    /// Validate and save the team settings. Every listed bot must exist. With
    /// `expected_updated_at`, a save based on outdated settings fails with
    /// `StoreError::Conflict`; pass `""` when no file was there.
    pub fn save_team_config(
        &self,
        cfg: TeamConfigFile,
        expected_updated_at: Option<&str>,
    ) -> Result<TeamConfigFile, BotsError> {
        Ok(self.save_team_config_and_clean(cfg, expected_updated_at)?.0)
    }

    /// `save_team_config`, which also returns what a bot that left the roster took with it
    /// from groups and rules, in words the owner can read.
    pub fn save_team_config_and_clean(
        &self,
        cfg: TeamConfigFile,
        expected_updated_at: Option<&str>,
    ) -> Result<(TeamConfigFile, Vec<String>), BotsError> {
        self.checked_team_config(&cfg)?;
        Ok(self
            .home
            .save_team_config_and_clean(&cfg, expected_updated_at)?)
    }

    /// The settings as they would be saved, or why they cannot be.
    pub(crate) fn checked_team_config(
        &self,
        cfg: &TeamConfigFile,
    ) -> Result<TeamConfigFile, BotsError> {
        let mut cfg = cfg.normalized();
        // A file that no longer loads may be replaced, so it is no reason to refuse.
        if let Ok(Some(stored)) = self.home.load_team_config() {
            cfg.remove_missing_workers(&stored);
        }
        validate_team_config(&cfg).map_err(StoreError::from)?;
        let listed = cfg.workers.iter().map(|w| &w.slug).chain(&cfg.host_slug);
        for slug in listed {
            if self.find_bot(slug)?.is_none() {
                return Err(BotsError::InvalidArg(format!(
                    "bot '@{slug}' does not exist; create it first or take it off the team"
                )));
            }
        }
        Ok(cfg)
    }

    /// Every bot, with its place in the team and whether it can take work right now.
    pub fn team_worker_overview(&self) -> Result<Vec<TeamWorkerOverview>, BotsError> {
        let cfg = self.team_config()?;
        let bots = self.home.list_bots()?;
        let db = self.home.open_db()?;
        let active = db.active_tasks_by_bot()?;
        let attempts = db.recent_attempts(1)?;
        Ok(bots
            .into_iter()
            .map(|bot| {
                let is_host = cfg.is_host(&bot.slug);
                let worker = cfg.worker(&bot.slug);
                let (eligible, reason) = match worker {
                    Some(w) => worker_status(w, Some(&bot)),
                    None if is_host => (false, "leads the team"),
                    None => (false, "not on the team"),
                };
                TeamWorkerOverview {
                    in_team: is_host || worker.is_some(),
                    is_host,
                    eligible,
                    reason: reason.to_string(),
                    role: bot.role.unwrap_or_default(),
                    access: bot.access_mode,
                    paused: bot.paused,
                    slug: bot.slug,
                    name: bot.name,
                    avatar: bot.avatar,
                    health: worker.map(|w| simple_health(w, eligible, &active, &attempts)),
                    // Router track: the starter role whose words count for a bot without
                    // skills.
                    borrowed_role: None,
                }
            })
            .collect())
    }

    /// Show which worker a text would go to, without side effects. `candidates[0]` is the
    /// pick unless `source` is `fallback_host`. For now this only counts the skills that
    /// appear in the text; the delegation engine replaces it with the real router.
    pub fn preview_worker_route(&self, text: &str) -> Result<RouteReason, BotsError> {
        self.score_workers(&self.team_config()?, text)
    }

    pub(crate) fn score_workers(
        &self,
        cfg: &TeamConfigFile,
        text: &str,
    ) -> Result<RouteReason, BotsError> {
        let text = text.trim().to_lowercase();
        if text.is_empty() {
            return Err(BotsError::InvalidArg("text cannot be empty".to_string()));
        }
        let mut ranked = Vec::with_capacity(cfg.workers.len());
        for worker in &cfg.workers {
            let bot = self.find_bot(&worker.slug)?;
            let (eligible, status) = worker_status(worker, bot.as_ref());
            let hits: Vec<&str> = worker
                .skills
                .iter()
                .map(String::as_str)
                .filter(|s| mentions_skill(&text, s))
                .collect();
            let reason = if !eligible {
                status.to_string()
            } else if hits.is_empty() {
                "no matching skill".to_string()
            } else {
                format!("matched: {}", hits.join(", "))
            };
            let score = WorkerScore {
                slug: worker.slug.clone(),
                score: hits.len() as f64,
                eligible,
                reason,
            };
            ranked.push((worker.priority, score));
        }
        // Stable sort: equal scores and priorities keep the roster order.
        ranked.sort_by(|(pa, a), (pb, b)| {
            (b.eligible.cmp(&a.eligible))
                .then(b.score.total_cmp(&a.score))
                .then(pb.cmp(pa))
        });
        let candidates: Vec<WorkerScore> = ranked.into_iter().map(|(_, score)| score).collect();
        let best = candidates.first().filter(|c| c.eligible && c.score > 0.0);
        let (source, confidence, detail) = match (best, &cfg.host_slug) {
            (Some(c), _) => (
                "skills",
                c.score / (c.score + 1.0),
                format!("@{} {}", c.slug, c.reason),
            ),
            (None, Some(host)) if cfg.fallback_to_host => (
                "fallback_host",
                0.0,
                format!("no worker matches, so @{host} answers"),
            ),
            (None, _) => ("skills", 0.0, "no worker matches".to_string()),
        };
        Ok(RouteReason {
            source: source.to_string(),
            confidence,
            detail,
            candidates,
            ..RouteReason::default()
        })
    }

    /// Store a new run in state `planning` and return at once.
    pub fn start_team_run(&self, p: StartRunParams) -> Result<DelegationRun, BotsError> {
        if p.gate
            .as_ref()
            .is_some_and(|g| g.shape == RequestShape::Direct)
        {
            return Err(BotsError::InvalidArg(
                "the host answers this message itself; it needs no team run".to_string(),
            ));
        }
        let config = self.team_config()?;
        if !config.enabled {
            return Err(BotsError::InvalidArg(
                "team mode is off; turn it on first".to_string(),
            ));
        }
        // Validation guarantees a host for an enabled team; it may still have been deleted.
        let host_slug = config.host_slug.clone().unwrap_or_default();
        let host = self.home.load_bot(&host_slug)?;
        if host.paused {
            return Err(BotsError::BotPaused(host.slug));
        }
        let db = self.home.open_db()?;
        if let Some(id) = &p.session_id {
            let session = db
                .get_session(id)?
                .ok_or_else(|| BotsError::InvalidArg("session not found".to_string()))?;
            if !can_dispatch_in_session(session.status) {
                return Err(BotsError::Store(StoreError::Conflict(format!(
                    "session '{}' is {}; only active sessions accept new tasks",
                    session.id, session.status
                ))));
            }
        }
        Ok(db.create_delegation(NewDelegationInput {
            host_slug: host.slug,
            session_id: p.session_id,
            origin: p.origin,
            dry_run: p.dry_run,
            request: p.request,
            config,
            mock_replies: p.mock_replies,
            gate: p.gate,
        })?)
    }

    /// Let a run that waits for approval continue.
    pub fn approve_team_run(&self, id: &str) -> Result<DelegationRun, BotsError> {
        let db = self.home.open_db()?;
        let approved = db.update_delegation_state(
            id,
            DelegationState::AwaitingApproval,
            DelegationState::Running,
            None,
            None,
        )?;
        let run = self.show_team_run(id)?;
        if approved {
            Ok(run)
        } else {
            Err(BotsError::Store(StoreError::Conflict(format!(
                "team run '{id}' is not waiting for approval ({})",
                run.state
            ))))
        }
    }

    /// Cancel a run and every task it still has queued, parked or running.
    pub fn cancel_team_run(
        &self,
        id: &str,
        reason: Option<&str>,
    ) -> Result<DelegationRun, BotsError> {
        Ok(self.home.open_db()?.cancel_delegation(id, reason)?)
    }

    pub fn show_team_run(&self, id: &str) -> Result<DelegationRun, BotsError> {
        Ok(self.home.open_db()?.require_delegation(id)?)
    }

    /// Newest runs first.
    pub fn list_team_runs(&self, limit: usize) -> Result<Vec<DelegationRun>, BotsError> {
        Ok(self.home.open_db()?.list_delegations(limit)?)
    }

    /// Create the chosen starter bots that do not exist yet (read-only, with persona and
    /// avatar) and put them on the team. `jeo` becomes the host when there is none. Bots
    /// that already exist keep their settings; running this twice changes nothing.
    pub fn install_team_templates(&self, ids: &[String]) -> Result<TeamConfigFile, BotsError> {
        let mut templates: Vec<TeamTemplate> = Vec::with_capacity(ids.len());
        for id in ids {
            let template = team_template(id.trim()).ok_or_else(|| {
                BotsError::InvalidArg(format!(
                    "unknown bot template (expected one of: {})",
                    BOT_AVATAR_IDS.join(", ")
                ))
            })?;
            if !templates.contains(&template) {
                templates.push(template);
            }
        }
        if templates.is_empty() {
            return Err(BotsError::InvalidArg(
                "choose at least one bot template".to_string(),
            ));
        }
        // Check the resulting team before creating any bot.
        let mut planned = self.team_config()?;
        add_to_team(&mut planned, &templates);
        validate_team_config(&planned).map_err(StoreError::from)?;
        for template in &templates {
            if self.find_bot(template.id)?.is_none() {
                self.create_template_bot(template, &planned)?;
            }
        }
        Ok(self
            .home
            .update_team_config(|cfg| Ok(add_to_team(cfg, &templates)))?)
    }

    /// Move a run one step forward. Called by the coordinator, which holds the run's lease.
    /// Placeholder until the delegation engine lands: it leaves the run untouched.
    #[allow(dead_code)] // The coordinator is not wired up yet.
    pub(crate) fn advance_team_run(
        &self,
        _id: &str,
        _executor_dry_run: bool,
    ) -> Result<AdvanceOutcome, BotsError> {
        Ok(AdvanceOutcome::Idle)
    }

    fn find_bot(&self, slug: &str) -> Result<Option<BotConfig>, BotsError> {
        match self.home.load_bot(slug) {
            Ok(bot) => Ok(Some(bot)),
            Err(StoreError::BotNotFound(_)) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn create_template_bot(
        &self,
        template: &TeamTemplate,
        team: &TeamConfigFile,
    ) -> Result<(), BotsError> {
        let bot = self.create_bot(CreateBotParams {
            name: template.name_en.to_string(),
            slug: Some(template.id.to_string()),
            description: Some(template.description.to_string()),
            access_mode: AccessMode::Readonly,
            workspace: self.default_team_workspace(team)?,
            model: None,
            provider: None,
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: Some(template.id.to_string()),
            soul: Some(template.soul.to_string()),
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })?;
        self.home.save_bot(&BotConfig {
            avatar: Some(template.avatar.to_string()),
            ..bot
        })?;
        Ok(())
    }

    /// The host's workspace, else any bot's, else a new folder next to the JeoBts home
    /// (bots may not work inside it).
    fn default_team_workspace(&self, team: &TeamConfigFile) -> Result<PathBuf, BotsError> {
        let bots = self.home.list_bots()?;
        let shared = bots
            .iter()
            .find(|b| team.is_host(&b.slug))
            .or(bots.first())
            .map(|b| PathBuf::from(&b.workspace))
            .filter(|p| p.is_dir());
        if let Some(dir) = shared {
            return Ok(dir);
        }
        let root = &self.home.root;
        let name = root.file_name().and_then(|n| n.to_str());
        let dir = root
            .with_file_name(format!("{}-workspaces", name.unwrap_or("jeo-bot")))
            .join("team");
        ensure_private_dir(&dir)?;
        Ok(dir)
    }
}

/// Whether a roster entry can take work right now, and why or why not.
fn worker_status(worker: &TeamWorker, bot: Option<&BotConfig>) -> (bool, &'static str) {
    match bot {
        None => (false, "bot no longer exists"),
        Some(_) if !worker.enabled => (false, "switched off in the team"),
        Some(b) if b.paused => (false, "bot is paused"),
        Some(_) => (true, "ready"),
    }
}

/// `text` is lower-case. English skills match whole words. Korean ones match anywhere,
/// because particles are written without a space.
fn mentions_skill(text: &str, skill: &str) -> bool {
    let skill = skill.to_lowercase();
    if skill.is_empty() {
        return false;
    }
    let joins = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    text.match_indices(&skill).any(|(start, found)| {
        !skill.is_ascii()
            || !(joins(text[..start].chars().next_back())
                || joins(text[start + found.len()..].chars().next()))
    })
}

/// Returns whether anything changed.
fn add_to_team(cfg: &mut TeamConfigFile, templates: &[TeamTemplate]) -> bool {
    let mut changed = false;
    for template in templates {
        if cfg.is_host(template.id) {
            continue;
        }
        if template.id == HOST_TEMPLATE_ID && cfg.host_slug.is_none() {
            cfg.remove_worker(template.id);
            cfg.host_slug = Some(template.id.to_string());
        } else if cfg.worker(template.id).is_none() {
            cfg.workers.push(template.to_worker());
        } else {
            continue;
        }
        changed = true;
    }
    changed
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::EditBotParams;
    use jeo_bot_store::{
        random_hex, BotHome, DelegatedTaskLink, NewDelegationItem, NewTaskInput, StateDb,
    };
    use jeo_bot_types::{
        AgentRole, TaskExecutionOptions, TaskRecord, TaskState, TeamApproval, ThinkingLevel,
        MAX_TEAM_WORKERS,
    };
    use std::fs;

    pub(crate) struct TempOrch {
        dir: PathBuf,
        pub(crate) orch: BotOrchestrator,
    }

    impl TempOrch {
        fn new(tag: &str) -> Self {
            let suffix = random_hex(6).unwrap();
            let dir = std::env::temp_dir().join(format!("jeo-bot-team-{tag}-{suffix}"));
            fs::create_dir_all(&dir).unwrap();
            let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
            orch.init().unwrap();
            Self { dir, orch }
        }

        /// The full starter team, switched on.
        pub(crate) fn with_team(tag: &str) -> Self {
            let t = Self::new(tag);
            let all: Vec<String> = BOT_AVATAR_IDS.iter().map(|s| s.to_string()).collect();
            let mut cfg = t.orch.install_team_templates(&all).unwrap();
            cfg.enabled = true;
            t.orch.save_team_config(cfg, None).unwrap();
            t
        }

        pub(crate) fn db(&self) -> StateDb {
            self.orch.home.open_db().unwrap()
        }
    }

    impl Drop for TempOrch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    pub(crate) fn params(request: &str) -> StartRunParams {
        StartRunParams {
            request: request.into(),
            session_id: None,
            origin: DelegationOrigin::Cli,
            dry_run: true,
            mock_replies: BTreeMap::new(),
            gate: None,
        }
    }

    pub(crate) fn start_child(db: &StateDb, run: &DelegationRun, worker: &str) -> TaskRecord {
        let items = db
            .insert_delegation_items(
                &run.id,
                &[NewDelegationItem {
                    title: "look it up".into(),
                    prompt: "find three facts".into(),
                    ..NewDelegationItem::default()
                }],
            )
            .unwrap();
        let route = RouteReason {
            source: "skills".into(),
            confidence: 1.0,
            ..RouteReason::default()
        };
        db.set_item_route(items[0].id, worker, &route).unwrap();
        db.update_delegation_state(
            &run.id,
            DelegationState::Planning,
            DelegationState::Running,
            None,
            None,
        )
        .unwrap();
        db.create_delegated_task(
            &run.id,
            DelegatedTaskLink::Item {
                item_id: items[0].id,
                lane: "auto",
            },
            NewTaskInput {
                bot_slug: worker.into(),
                title: "look it up".into(),
                prompt: "find three facts".into(),
                mode: "auto".into(),
                requested_thinking: ThinkingLevel::Auto,
                parent_task_id: None,
                execution_options: TaskExecutionOptions {
                    role: Some(AgentRole::Chat),
                    ..TaskExecutionOptions::default()
                },
            },
            None,
            None,
        )
        .unwrap()
    }

    #[test]
    fn templates_create_missing_readonly_bots_and_are_idempotent() {
        let t = TempOrch::new("templates");
        assert_eq!(t.orch.team_config().unwrap(), TeamConfigFile::default());
        assert!(t.orch.install_team_templates(&[]).is_err());
        let err = t.orch.install_team_templates(&ids(&["nubi", "ghost"]));
        assert!(err.unwrap_err().to_string().contains("expected one of"));
        assert!(t.orch.list_bots().unwrap().is_empty(), "all or nothing");

        let cfg = t
            .orch
            .install_team_templates(&ids(&["nubi", "jeo", "nubi"]))
            .unwrap();
        assert_eq!(cfg.host_slug.as_deref(), Some("jeo"));
        assert!(
            !cfg.enabled,
            "switching the team on stays a separate choice"
        );
        assert_eq!(cfg.workers.len(), 1);
        assert_eq!(cfg.workers[0].slug, "nubi");
        assert!(!cfg.workers[0].allow_coding);
        for slug in ["jeo", "nubi"] {
            let bot = t.orch.show_bot(slug).unwrap();
            assert_eq!(bot.avatar.as_deref(), Some(slug));
            assert_eq!(bot.access_mode, AccessMode::Readonly);
            assert!(!PathBuf::from(&bot.workspace).starts_with(&t.orch.home.root));
            assert_eq!(
                t.orch.home.read_soul(slug).unwrap(),
                team_template(slug).unwrap().soul
            );
        }

        // A bot the owner has changed is left alone, and so is an unchanged team.
        let edit = EditBotParams {
            name: Some("My Nubi".into()),
            ..EditBotParams::default()
        };
        t.orch.edit_bot("nubi", edit).unwrap();
        let again = t.orch.install_team_templates(&ids(&["jeo", "nubi"]));
        assert_eq!(again.unwrap(), cfg);
        assert_eq!(t.orch.show_bot("nubi").unwrap().name, "My Nubi");
    }

    #[test]
    fn jeo_joins_as_a_worker_when_another_bot_is_host() {
        let t = TempOrch::new("host");
        t.orch.install_team_templates(&ids(&["memo"])).unwrap();
        let mut cfg = t.orch.team_config().unwrap();
        cfg.workers.clear();
        cfg.host_slug = Some("memo".into());
        t.orch.save_team_config(cfg, None).unwrap();
        let cfg = t.orch.install_team_templates(&ids(&["jeo"])).unwrap();
        assert_eq!(cfg.host_slug.as_deref(), Some("memo"));
        assert!(cfg.worker("jeo").is_some());

        // Without a host, an existing worker entry for jeo is promoted.
        let mut cfg = cfg;
        cfg.host_slug = None;
        t.orch.save_team_config(cfg, None).unwrap();
        let cfg = t.orch.install_team_templates(&ids(&["jeo"])).unwrap();
        assert_eq!(cfg.host_slug.as_deref(), Some("jeo"));
        assert!(cfg.worker("jeo").is_none());
    }

    #[test]
    fn a_full_team_refuses_templates_before_creating_bots() {
        let t = TempOrch::new("full");
        let workers = (0..MAX_TEAM_WORKERS)
            .map(|i| TeamWorker {
                slug: format!("w{i}"),
                ..TeamWorker::default()
            })
            .collect();
        let full = TeamConfigFile {
            workers,
            ..TeamConfigFile::default()
        };
        t.orch.home.save_team_config(&full, None).unwrap();
        assert!(t.orch.install_team_templates(&ids(&["nubi"])).is_err());
        assert!(t.orch.list_bots().unwrap().is_empty());
    }

    #[test]
    fn saving_the_team_checks_bots_and_outdated_edits() {
        let t = TempOrch::with_team("save");
        let cfg = t.orch.team_config().unwrap();
        let mut ghost = cfg.clone();
        ghost.workers[0].slug = "ghost".into();
        let err = t.orch.save_team_config(ghost, None).unwrap_err();
        assert!(err.to_string().contains("'@ghost' does not exist"), "{err}");
        let mut invalid = cfg.clone();
        invalid.max_items = 0;
        let err = t.orch.save_team_config(invalid, None).unwrap_err();
        assert!(err.to_string().contains("max_items"), "{err}");

        let stamp = cfg.updated_at.clone();
        t.orch.save_team_config(cfg.clone(), Some(&stamp)).unwrap();
        assert!(matches!(
            t.orch.save_team_config(cfg, Some(&stamp)),
            Err(BotsError::Store(StoreError::Conflict(_)))
        ));
    }

    #[test]
    fn overview_explains_every_bot() {
        let t = TempOrch::with_team("overview");
        let mut cfg = t.orch.team_config().unwrap();
        cfg.workers.retain(|w| w.slug != "pixel");
        for w in &mut cfg.workers {
            w.enabled = w.slug != "memo";
        }
        t.orch.save_team_config(cfg, None).unwrap();
        let edit = EditBotParams {
            paused: Some(true),
            role: Some(AgentRole::Coding),
            ..EditBotParams::default()
        };
        t.orch.edit_bot("dalkak", edit).unwrap();

        let rows = t.orch.team_worker_overview().unwrap();
        assert_eq!(rows.len(), BOT_AVATAR_IDS.len());
        let row = |slug: &str| rows.iter().find(|r| r.slug == slug).unwrap();
        assert!(row("nubi").eligible && row("nubi").in_team);
        assert_eq!(row("nubi").avatar.as_deref(), Some("nubi"));
        assert!(row("jeo").is_host && row("jeo").in_team && !row("jeo").eligible);
        assert_eq!(row("pixel").reason, "not on the team");
        assert!(!row("pixel").in_team);
        assert_eq!(row("memo").reason, "switched off in the team");
        assert_eq!(row("dalkak").reason, "bot is paused");
        assert!(row("dalkak").paused && !row("dalkak").eligible);
        assert_eq!(row("dalkak").role, AgentRole::Coding);
    }

    #[test]
    fn route_preview_matches_korean_and_english_skills() {
        let t = TempOrch::with_team("route");
        for (text, slug) in [
            ("경쟁사 자료를 조사해서 비교해줘", "nubi"),
            ("Please debug this script", "dalkak"),
            ("이번 주 일정이랑 마감 계획 세워줘", "jaekkak"),
            ("회의록 요약 부탁해", "memo"),
            ("research해줘", "nubi"),
        ] {
            let route = t.orch.preview_worker_route(text).unwrap();
            assert_eq!(route.source, "skills", "{text}");
            assert_eq!(route.candidates[0].slug, slug, "{text}: {route:?}");
            assert!(route.confidence > 0.0 && route.confidence < 1.0);
            assert!(route.detail.contains(slug));
        }
        // "building" contains "ui", which is not a request for the designer.
        let route = t.orch.preview_worker_route("the building is tall").unwrap();
        assert_eq!(route.source, "fallback_host");
        assert_eq!(route.confidence, 0.0);
        assert!(route.detail.contains("@jeo"));
        assert!(t.orch.preview_worker_route("  ").is_err());

        let paused = EditBotParams {
            paused: Some(true),
            ..EditBotParams::default()
        };
        t.orch.edit_bot("nubi", paused).unwrap();
        let route = t.orch.preview_worker_route("research").unwrap();
        assert_eq!(route.source, "fallback_host");
        let nubi = route.candidates.iter().find(|c| c.slug == "nubi").unwrap();
        assert!(!nubi.eligible);
        assert_eq!(nubi.reason, "bot is paused");
        assert!(t.db().list_tasks(None, None, 10).unwrap().is_empty());
        assert!(t.orch.list_team_runs(10).unwrap().is_empty());
    }

    #[test]
    fn starting_a_run_only_stores_it() {
        let t = TempOrch::with_team("start");
        let run = t.orch.start_team_run(params("plan my trip")).unwrap();
        assert_eq!(run.state, DelegationState::Planning);
        assert_eq!(run.host_slug, "jeo");
        assert!(run.dry_run && run.items.is_empty());
        assert_eq!(run.config, t.orch.team_config().unwrap());
        assert_eq!(t.orch.show_team_run(&run.id).unwrap(), run);
        assert_eq!(t.orch.list_team_runs(5).unwrap(), [run.clone()]);
        assert!(t.db().list_tasks(None, None, 10).unwrap().is_empty());
        assert_eq!(
            t.orch.advance_team_run(&run.id, true).unwrap(),
            AdvanceOutcome::Idle
        );
        assert!(matches!(
            t.orch.show_team_run("run-missing"),
            Err(BotsError::Store(StoreError::DelegationNotFound(_)))
        ));

        assert!(t.orch.start_team_run(params("   ")).is_err());
        let mut foreign = params("hi");
        foreign.session_id = Some("no-such-session".into());
        assert!(t.orch.start_team_run(foreign).is_err());
        let paused = EditBotParams {
            paused: Some(true),
            ..EditBotParams::default()
        };
        t.orch.edit_bot("jeo", paused).unwrap();
        assert!(matches!(
            t.orch.start_team_run(params("hi")),
            Err(BotsError::BotPaused(_))
        ));
        let mut off = t.orch.team_config().unwrap();
        off.enabled = false;
        t.orch.save_team_config(off, None).unwrap();
        let err = t.orch.start_team_run(params("hi")).unwrap_err();
        assert!(err.to_string().contains("team mode is off"), "{err}");
        assert_eq!(t.orch.list_team_runs(5).unwrap().len(), 1);
    }

    #[test]
    fn approval_only_works_while_a_run_waits_for_it() {
        let t = TempOrch::with_team("approve");
        let mut cfg = t.orch.team_config().unwrap();
        cfg.approval = TeamApproval::Plan;
        t.orch.save_team_config(cfg, None).unwrap();
        let run = t.orch.start_team_run(params("hi")).unwrap();
        assert!(matches!(
            t.orch.approve_team_run(&run.id),
            Err(BotsError::Store(StoreError::Conflict(_)))
        ));
        t.db()
            .update_delegation_state(
                &run.id,
                DelegationState::Planning,
                DelegationState::AwaitingApproval,
                None,
                None,
            )
            .unwrap();
        let approved = t.orch.approve_team_run(&run.id).unwrap();
        assert_eq!(approved.state, DelegationState::Running);
        assert!(t.orch.approve_team_run(&run.id).is_err());
        assert!(matches!(
            t.orch.approve_team_run("run-missing"),
            Err(BotsError::Store(StoreError::DelegationNotFound(_)))
        ));
    }

    #[test]
    fn cancelling_a_run_cancels_child_tasks() {
        let t = TempOrch::with_team("cancel");
        let db = t.db();
        let run = t.orch.start_team_run(params("look things up")).unwrap();
        let child = start_child(&db, &run, "nubi");
        assert_eq!(child.state, TaskState::Queued);
        assert!(child.dry_run);

        let cancelled = t.orch.cancel_team_run(&run.id, Some("never mind")).unwrap();
        assert_eq!(cancelled.state, DelegationState::Cancelled);
        assert_eq!(cancelled.error.as_deref(), Some("never mind"));
        assert_eq!(cancelled.items[0].state, "cancelled");
        let child = db.get_task(child.id).unwrap().unwrap();
        assert_eq!(child.state, TaskState::Cancelled);
        assert!(matches!(
            t.orch.cancel_team_run(&run.id, None),
            Err(BotsError::Store(StoreError::Conflict(_)))
        ));
    }

    #[test]
    fn edit_bot_sets_and_clears_avatar_soul_and_allow_lists() {
        let t = TempOrch::new("edit");
        t.orch.install_team_templates(&ids(&["memo"])).unwrap();
        let skills = t.dir.join("skills");
        fs::create_dir_all(&skills).unwrap();
        let bot = t
            .orch
            .edit_bot(
                "memo",
                EditBotParams {
                    avatar: Some(Some(" pixel ".into())),
                    soul: Some("# Memo\n짧게 답해요.".into()),
                    tools_allow: Some(vec!["read".into()]),
                    skills_allow: Some(vec!["notes".into()]),
                    skills_dirs: Some(vec![skills.to_string_lossy().to_string()]),
                    ..EditBotParams::default()
                },
            )
            .unwrap();
        assert_eq!(bot.avatar.as_deref(), Some("pixel"));
        assert_eq!(bot.tools_allow.as_deref(), Some(&["read".to_string()][..]));
        assert!(bot.skills_allow.is_some() && bot.skills_dirs.is_some());
        let soul = || t.orch.home.read_soul("memo").unwrap();
        assert_eq!(soul(), "# Memo\n짧게 답해요.");

        // A refused edit changes neither bot.json nor SOUL.md.
        for bad in [
            EditBotParams {
                name: Some("Changed".into()),
                avatar: Some(Some("dragon".into())),
                soul: Some("other".into()),
                ..EditBotParams::default()
            },
            EditBotParams {
                name: Some("Changed".into()),
                soul: Some("sk-ant-api03-SUPERSECRETVALUE123456".into()),
                ..EditBotParams::default()
            },
        ] {
            assert!(t.orch.edit_bot("memo", bad).is_err());
            assert_eq!(t.orch.show_bot("memo").unwrap(), bot);
            assert!(soul().starts_with("# Memo"));
        }

        let untouched = t.orch.edit_bot("memo", EditBotParams::default()).unwrap();
        assert_eq!(untouched.avatar.as_deref(), Some("pixel"));
        assert!(untouched.tools_allow.is_some());
        let cleared = t
            .orch
            .edit_bot(
                "memo",
                EditBotParams {
                    avatar: Some(None),
                    clear_tools_allow: true,
                    clear_skills_allow: true,
                    clear_skills_dirs: true,
                    ..EditBotParams::default()
                },
            )
            .unwrap();
        assert_eq!(cleared.avatar, None);
        assert_eq!(cleared.tools_allow, None);
        assert_eq!(cleared.skills_allow, None);
        assert_eq!(cleared.skills_dirs, None);
        assert!(soul().starts_with("# Memo"), "no soul given, none written");
    }
}
