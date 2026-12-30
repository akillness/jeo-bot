//! Routing side of the hosted team: the gate that decides how a chat message is handled, the
//! route preview, the owner's answers and corrections, and the routing report.

use crate::chat_history::linked_context;
use crate::team_router::{team_mentions, JevUse};
use crate::team_text::ChatNotice;
use crate::{BotOrchestrator, BotsError, StartRunParams, SubmitTaskOptions, TaskExecutor};
use jeo_bot_agent::worker_router::{is_calibrated_tier, FLAG_REROUTED, JEV_NONE};
use jeo_bot_ai::ProviderKind;
use jeo_bot_store::RunChat;
use jeo_bot_types::{
    AgentRole, DelegationOrigin, DelegationRun, ExecutionMode, GateDecision, ItemAction,
    JevRuntimeMode, RequestShape, TaskRecord, TeamConfigFile, TeamJevStatus, TeamRoutePreview,
    TeamRouteReport, HOST_TARGET, MAX_OPEN_TEAM_RUNS, MAX_TEAM_REQUEST_CHARS,
};

/// Days of the JEV log the report covers.
const REPORT_DAYS: u32 = 30;
/// Newest stored runs the report looks at.
const REPORT_RUNS: usize = 200;
/// When the report suggests to let JEV decide alone.
const STRICT_MIN_DISAGREEMENTS: u32 = 30;
const STRICT_MIN_JEV_RIGHT: u32 = 20;
const STRICT_MAX_P95_MS: u64 = 250;
const STRICT_MAX_UNAVAILABLE_PCT: u32 = 5;

/// A chat message on its way to a bot or, if that bot leads the team, to a team run.
#[derive(Debug, Clone)]
pub struct ChatSubmission {
    pub bot_slug: String,
    pub prompt: String,
    pub opts: SubmitTaskOptions,
    pub origin: DelegationOrigin,
    /// `opts.parent_task_id` was filled in by session dispatch, not named by the client. Only
    /// a parent the client chose keeps a message away from the team.
    pub auto_parent: bool,
}

/// What became of a chat message.
#[derive(Debug, Clone)]
pub enum ChatOutcome {
    /// The bot answers it as usual (HTTP 201 `{task}`).
    Task {
        task: TaskRecord,
        /// One line for the owner, such as why the team could not take the message.
        notice: Option<String>,
    },
    /// The team works on it (HTTP 202 `{run}`).
    Run(DelegationRun),
}

/// What the team said to a chat message.
#[derive(Debug, Clone)]
pub enum TeamTry {
    Started(Box<DelegationRun>),
    /// The bot answers itself as usual, with this line for the owner.
    HostAnswers(Option<String>),
}

impl BotOrchestrator {
    /// Decide whether the host answers a chat message itself, passes it to one worker or
    /// plans team work. Creates nothing. It may wait up to 300 ms for JEV, and without an
    /// answer the word rules decide. The caller has checked that the team is on and
    /// `auto_delegate` too; this decides either way, and may show the text to the gateway.
    pub fn decide_team_gate(
        &self,
        text: &str,
        _session_id: Option<&str>,
    ) -> Result<GateDecision, BotsError> {
        self.team_gate(text, false)
    }

    /// Dry runs need no login and never ask JEV.
    fn team_gate(&self, text: &str, dry_run: bool) -> Result<GateDecision, BotsError> {
        let text = checked_request(text)?;
        let view = self.team_view(self.team_config()?, dry_run)?;
        let open = self.home.open_db()?.list_active_delegation_ids()?.len();
        if open < MAX_OPEN_TEAM_RUNS {
            let jev_use = if dry_run { JevUse::Never } else { JevUse::Live };
            return Ok(self.run_team_gate(&view, text, jev_use)?.decision);
        }
        // No room for another run: the host answers, and the owner gets a notice if the team
        // would have been asked.
        let decision = self.run_team_gate(&view, text, JevUse::Never)?.decision;
        if decision.shape == RequestShape::Direct {
            return Ok(decision);
        }
        Ok(GateDecision {
            shape: RequestShape::Direct,
            source: "limit".to_string(),
            parts: None,
            route: None,
        })
    }

    /// Show how a text would be routed, with the saved settings or with unsaved ones, which
    /// must pass the same checks as a save. JEV is asked as in real use, but nothing is
    /// recorded. `route` says where the text would go as one piece of work, whatever the
    /// gate decides.
    pub fn preview_team_route(
        &self,
        text: &str,
        config: Option<TeamConfigFile>,
    ) -> Result<TeamRoutePreview, BotsError> {
        self.preview_team_route_for(text, config, false)
    }

    /// The same for a host that only does dry runs, which need no AI.
    pub fn preview_team_route_for(
        &self,
        text: &str,
        config: Option<TeamConfigFile>,
        dry_run: bool,
    ) -> Result<TeamRoutePreview, BotsError> {
        let text = checked_request(text)?;
        let cfg = match config {
            Some(unsaved) => self.checked_team_config(&unsaved)?,
            None => self.team_config()?,
        };
        if !dry_run {
            self.look_for_an_ai();
        }
        let view = self.team_view(cfg, dry_run)?;
        let outcome = self.run_team_gate(&view, text, JevUse::Preview)?;
        Ok(TeamRoutePreview {
            route: outcome.route,
            gate: outcome.decision,
        })
    }

    /// Send a chat message to its bot, or start a team run when the bot is the host and the
    /// gate says so. `executor` is `None` when this process runs no tasks itself.
    pub fn submit_chat_or_team(
        &self,
        executor: Option<&TaskExecutor>,
        chat: ChatSubmission,
    ) -> Result<ChatOutcome, BotsError> {
        let notice = match self.offer_to_team(executor, &chat) {
            TeamTry::Started(run) => return Ok(ChatOutcome::Run(*run)),
            TeamTry::HostAnswers(notice) => notice,
        };
        let task = match executor {
            Some(exec) => exec.submit_task(&chat.bot_slug, &chat.prompt, chat.opts),
            None => self.submit_task_headless(&chat.bot_slug, &chat.prompt, chat.opts),
        }?;
        Ok(ChatOutcome::Task { task, notice })
    }

    /// Start a run for a chat message if it is one for the team. Trouble with the team never
    /// costs the owner an answer: the host gives one, and a line says what happened.
    pub fn offer_to_team(&self, executor: Option<&TaskExecutor>, chat: &ChatSubmission) -> TeamTry {
        self.try_team(executor, chat).unwrap_or_else(|e| {
            let notice = ChatNotice {
                request: &chat.prompt,
                host: &chat.bot_slug,
            };
            TeamTry::HostAnswers(Some(notice.team_cannot(&e.to_string())))
        })
    }

    /// The rules of design 3.2.
    fn try_team(
        &self,
        executor: Option<&TaskExecutor>,
        chat: &ChatSubmission,
    ) -> Result<TeamTry, BotsError> {
        let alone = Ok(TeamTry::HostAnswers(None));
        let text = chat.prompt.trim();
        // Which bot leads the team cannot be told from broken settings, so every bot says that
        // they are broken.
        let cfg = self.team_config();
        let team_chat = cfg.as_ref().map_or(true, |cfg| {
            cfg.enabled && cfg.auto_delegate && cfg.is_host(&chat.bot_slug)
        });
        if text.is_empty() || !team_chat || !self.is_plain_chat(chat)? {
            return alone;
        }
        let cfg = cfg?;
        let dry_run = chat.opts.ask.dry_run || executor.is_some_and(TaskExecutor::is_dry_run);
        let gate = self.team_gate(text, dry_run)?;
        let notice = ChatNotice {
            request: text,
            host: &chat.bot_slug,
        };
        if gate.shape == RequestShape::Direct {
            let out = gate
                .route
                .as_ref()
                .filter(|r| gate.source == "mention" && r.flags.iter().any(|f| f == FLAG_REROUTED));
            return Ok(TeamTry::HostAnswers(match out {
                Some(route) => Some(notice.named_bots_are_out(&team_mentions(&cfg, text), route)),
                None if gate.source == "limit" => {
                    let waiting = self.home.open_db()?.list_delegations_waiting_for_owner()?;
                    Some(notice.too_many_runs(&waiting))
                }
                None => None,
            }));
        }
        let session = chat.opts.session_id.as_deref().map(str::trim);
        let session = session.filter(|s| !s.is_empty());
        let params = StartRunParams {
            request: text.to_string(),
            session_id: session.map(str::to_string),
            origin: chat.origin,
            dry_run,
            mock_replies: chat.opts.ask.mock_replies.clone(),
            gate: Some(gate),
        };
        let place = match session {
            Some(_) => RunChat::default(),
            None => self.place_in_chat(chat)?,
        };
        let run = self.start_team_run_in_chat(params, &place)?;
        Ok(TeamTry::Started(Box::new(run)))
    }

    /// What was said before a message of a chat without a session.
    fn place_in_chat(&self, chat: &ChatSubmission) -> Result<RunChat, BotsError> {
        let (host, ask) = (&chat.bot_slug, &chat.opts.ask);
        let parent = chat.opts.parent_task_id;
        let after_run = ask.after_run.clone();
        let db = self.home.open_db()?;
        let context = linked_context(&db, host, &ask.history, parent, after_run.as_deref());
        Ok(RunChat {
            context: context.text,
            channel_text: context.channel_text || ask.after_channel_text,
            parent_task_id: parent,
            after_run,
        })
    }

    /// The owner chose nothing special for this message: no model, account, agent, workspace
    /// or role, no confirmation and no task to follow up on.
    fn is_plain_chat(&self, chat: &ChatSubmission) -> Result<bool, BotsError> {
        let opts = &chat.opts;
        let ask = &opts.ask;
        let bot = self.home.load_bot(&chat.bot_slug)?;
        let router_mode = matches!(
            opts.mode,
            None | Some(ExecutionMode::Auto | ExecutionMode::Router { .. })
        );
        let router_provider = matches!(ask.provider, None | Some(ProviderKind::Router));
        Ok(
            ask.role.unwrap_or(bot.role.unwrap_or_default()) == AgentRole::Chat
                && router_mode
                && router_provider
                && ask.agent.is_none()
                && ask.model.is_none()
                && ask.managed_account.is_none()
                && ask.workspace_override.is_none()
                && !opts.require_confirm
                && (chat.auto_parent || opts.parent_task_id.is_none()),
        )
    }

    /// Answer the question an item of a run asks the owner. Fails with `Conflict` when the
    /// item is not waiting, so a second click changes nothing.
    pub fn resolve_team_item(
        &self,
        run_id: &str,
        ordinal: u32,
        action: ItemAction,
    ) -> Result<DelegationRun, BotsError> {
        let item_id = self.team_item_id(run_id, ordinal)?;
        self.home
            .open_db()?
            .resolve_item_question(item_id, action)?;
        self.wake_team();
        self.show_team_run(run_id)
    }

    /// Store "should have been ...": the bot the owner would have picked for an item, or
    /// `host`. It feeds the report and re-runs nothing.
    pub fn label_team_item(
        &self,
        run_id: &str,
        ordinal: u32,
        slug: &str,
    ) -> Result<DelegationRun, BotsError> {
        let item_id = self.team_item_id(run_id, ordinal)?;
        self.home
            .open_db()?
            .set_item_owner_worker(item_id, slug.trim())?;
        self.show_team_run(run_id)
    }

    /// How well routing did. Agreement between JEV and the word rules is not accuracy; only
    /// the owner's corrections say who was right.
    pub fn team_route_report(&self) -> Result<TeamRouteReport, BotsError> {
        let log = self.team_jev_log(REPORT_DAYS)?;
        let mut report = TeamRouteReport {
            days: REPORT_DAYS,
            decisions: log.decisions,
            unavailable: log.unavailable,
            agreed: log.agreed,
            p95_ms: log.p95_ms,
            ..TeamRouteReport::default()
        };
        for run in self.list_team_runs(REPORT_RUNS)? {
            if !run.dry_run {
                count_corrections(&mut report, &run);
            }
        }
        let calibrated = log.tier.as_deref().is_some_and(is_calibrated_tier);
        let strict = self.team_config()?.effective_jev_mode() == JevRuntimeMode::Enforce;
        report.suggest_strict = calibrated && !strict && deserves_strict(&report);
        Ok(report)
    }

    /// Whether JEV helps to pick right now. Never asks the gateway.
    pub fn team_jev_status(&self) -> Result<TeamJevStatus, BotsError> {
        Ok(self.team_jev_status_of(&self.team_config()?))
    }

    fn team_item_id(&self, run_id: &str, ordinal: u32) -> Result<i64, BotsError> {
        let run = self.show_team_run(run_id)?;
        let item = run.items.iter().find(|i| i.ordinal == ordinal);
        item.map(|i| i.id).ok_or_else(|| {
            BotsError::InvalidArg(format!("team run '{}' has no item {ordinal}", run.id))
        })
    }
}

fn count_corrections(report: &mut TeamRouteReport, run: &DelegationRun) {
    for item in &run.items {
        let Some(route) = &item.route else { continue };
        let jev = route.jev.as_ref();
        if jev.is_some_and(|j| j.note == "changed_pick") {
            report.changed_picks += 1;
        }
        let Some(right) = item.owner_worker.as_deref() else {
            continue;
        };
        report.corrected += 1;
        let rules = route.baseline.as_deref();
        if rules == Some(right) {
            report.rules_right += 1;
        }
        let Some(pick) = jev.and_then(|j| j.pick.as_deref()) else {
            continue;
        };
        let pick = if pick == JEV_NONE { HOST_TARGET } else { pick };
        report.corrected_with_jev += 1;
        report.jev_right += u32::from(pick == right);
        if rules.is_some_and(|r| r != pick) {
            report.disagreed += 1;
            report.jev_right_in_disagreement += u32::from(pick == right);
        }
    }
}

/// JEV was right often enough where it disagreed with the word rules, and answers reliably.
/// The calibration of the model is checked separately.
fn deserves_strict(report: &TeamRouteReport) -> bool {
    report.disagreed >= STRICT_MIN_DISAGREEMENTS
        && report.jev_right_in_disagreement >= STRICT_MIN_JEV_RIGHT
        && report.p95_ms.is_some_and(|ms| ms < STRICT_MAX_P95_MS)
        && report.unavailable * 100 < report.decisions * STRICT_MAX_UNAVAILABLE_PCT
}

/// A request without the space around it. Every entry point has the same limits.
pub(crate) fn checked_request(text: &str) -> Result<&str, BotsError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(BotsError::InvalidArg("text cannot be empty".to_string()));
    }
    if text.chars().count() > MAX_TEAM_REQUEST_CHARS {
        return Err(BotsError::InvalidArg(format!(
            "text must be at most {MAX_TEAM_REQUEST_CHARS} characters"
        )));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestrate::tests::{params, start_child, TempOrch};
    use crate::EditBotParams;
    use jeo_bot_store::{NewDelegationItem, StoreError};
    use jeo_bot_types::{
        AttemptOutcome, DelegationState, JevRouteEvidence, OwnerQuestion, RouteMatch, RouteReason,
        RouteRule, TeamWorker, WorkerPool, WorkerState,
    };

    fn chat(bot: &str, prompt: &str) -> ChatSubmission {
        let mut opts = SubmitTaskOptions::default();
        opts.ask.dry_run = true;
        ChatSubmission {
            bot_slug: bot.into(),
            prompt: prompt.into(),
            opts,
            origin: DelegationOrigin::Web,
            auto_parent: false,
        }
    }

    fn rule(name: &str, to: &[&str]) -> RouteRule {
        RouteRule {
            name: name.into(),
            when: RouteMatch {
                keywords: vec![name.into()],
                ..RouteMatch::default()
            },
            send_to: to.iter().map(|s| s.to_string()).collect(),
            ..RouteRule::default()
        }
    }

    #[test]
    fn a_preview_uses_unsaved_settings_and_changes_nothing() {
        let t = TempOrch::with_team("preview");
        t.signed_in();
        let saved = t.orch.team_config().unwrap();
        let got = t.orch.preview_team_route("research this", None).unwrap();
        assert_eq!(got.route.candidates[0].slug, "nubi");
        assert_eq!(got.gate.shape, RequestShape::Single);
        assert_eq!(got.gate.source, "one_job");
        assert_eq!(got.gate.route.as_ref(), Some(&got.route));
        assert_eq!(
            got.gate,
            t.orch.decide_team_gate("research this", None).unwrap()
        );
        let small_talk = t.orch.decide_team_gate("hi", None).unwrap();
        assert_eq!(small_talk.shape, RequestShape::Direct);
        assert_eq!(small_talk.source, "small_talk");

        // Without the researcher, and with a rule that still names it.
        let mut unsaved = saved.clone();
        unsaved.rules = vec![rule("facts", &["@nubi", "host"])];
        unsaved.workers.retain(|w| w.slug != "nubi");
        let got = t
            .orch
            .preview_team_route("research this", Some(unsaved.clone()))
            .unwrap();
        assert_eq!(got.route.source, "fallback_host");
        assert!(got.route.candidates.iter().all(|c| c.slug != "nubi"));

        // The checks of a save apply.
        unsaved.workers[0].slug = "ghost".into();
        let err = t.orch.preview_team_route("hi", Some(unsaved)).unwrap_err();
        assert!(err.to_string().contains("'@ghost' does not exist"), "{err}");
        let mut unsaved = saved.clone();
        unsaved.rules = vec![rule("facts", &["nowhere"])];
        assert!(t.orch.preview_team_route("hi", Some(unsaved)).is_err());
        let long = "x".repeat(MAX_TEAM_REQUEST_CHARS + 1);
        for text in ["  ", long.as_str()] {
            assert!(t.orch.decide_team_gate(text, None).is_err());
            assert!(t.orch.preview_team_route(text, None).is_err());
        }

        assert_eq!(t.orch.team_config().unwrap(), saved);
        assert!(t.orch.list_team_runs(5).unwrap().is_empty());
        assert!(t.db().list_tasks(None, None, 10).unwrap().is_empty());
    }

    #[test]
    fn a_chat_message_reaches_its_bot_with_and_without_an_executor() {
        let t = TempOrch::with_team("chat");
        let own = BotOrchestrator::new(t.orch.home.clone());
        let exec = TaskExecutor::start_with_options(own, None, true).unwrap();
        for (executor, bot) in [(None, "nubi"), (Some(&exec), "jeo")] {
            let sent = t.orch.submit_chat_or_team(executor, chat(bot, "hello"));
            let ChatOutcome::Task { task, notice } = sent.unwrap() else {
                panic!("no team run expected");
            };
            assert_eq!((task.bot_slug.as_str(), notice), (bot, None));
            assert_eq!(task.execution_options.delegation, None);
        }
        assert!(t
            .orch
            .submit_chat_or_team(Some(&exec), chat("jeo", " "))
            .is_err());
        exec.shutdown_and_join();
        let paused = EditBotParams {
            paused: Some(true),
            ..EditBotParams::default()
        };
        t.orch.edit_bot("jeo", paused).unwrap();
        assert!(matches!(
            t.orch.submit_chat_or_team(None, chat("jeo", "hello")),
            Err(BotsError::BotPaused(_))
        ));
        assert!(t.orch.list_team_runs(5).unwrap().is_empty());
    }

    #[test]
    fn a_run_keeps_its_gate_and_direct_messages_start_none() {
        let t = TempOrch::with_team("gate");
        let gate = |shape| GateDecision {
            shape,
            source: "one_job".into(),
            parts: None,
            route: Some(t.orch.preview_worker_route("research").unwrap()),
        };
        let mut p = params("research this");
        p.gate = Some(gate(RequestShape::Single));
        let run = t.orch.start_team_run(p.clone()).unwrap();
        assert_eq!(run.gate, p.gate);
        p.gate = Some(gate(RequestShape::Direct));
        assert!(matches!(
            t.orch.start_team_run(p),
            Err(BotsError::InvalidArg(_))
        ));

        for i in 0..4 {
            t.orch.start_team_run(params(&format!("r{i}"))).unwrap();
        }
        assert!(matches!(
            t.orch.start_team_run(params("one too many")),
            Err(BotsError::Store(StoreError::Conflict(_)))
        ));
    }

    #[test]
    fn saving_and_deleting_name_what_leaves_groups_and_rules() {
        let t = TempOrch::with_team("clean");
        let mut cfg = t.orch.team_config().unwrap();
        cfg.pools = vec![WorkerPool {
            name: "readers".into(),
            workers: vec!["kkom".into(), "memo".into()],
            ..WorkerPool::default()
        }];
        cfg.rules = vec![rule("mail", &["@tok"]), rule("notes", &["readers"])];
        let (saved, removed) = t.orch.save_team_config_and_clean(cfg, None).unwrap();
        assert!(removed.is_empty());

        let mut page = saved.clone();
        page.workers.retain(|w| w.slug != "tok" && w.slug != "memo");
        let (left, removed) = t
            .orch
            .save_team_config_and_clean(page, Some(&saved.updated_at))
            .unwrap();
        assert_eq!(removed, ["rule 'mail'", "'@memo' in group 'readers'"]);
        assert_eq!((left.pools.len(), left.rules.len()), (1, 1));

        t.orch.remove_bot("kkom").unwrap();
        let left = t.orch.team_config().unwrap();
        assert!(left.worker("kkom").is_none());
        assert!(left.pools.is_empty() && left.rules.is_empty());

        // A worker who becomes the host leaves them too.
        let mut cfg = left;
        cfg.host_slug = None;
        cfg.enabled = false;
        cfg.workers.push(TeamWorker {
            slug: "jeo".into(),
            ..TeamWorker::default()
        });
        cfg.rules = vec![rule("plans", &["@jeo", "@nubi"])];
        t.orch.save_team_config(cfg, None).unwrap();
        let cfg = t.orch.install_team_templates(&["jeo".to_string()]).unwrap();
        assert!(cfg.is_host("jeo"));
        assert_eq!(cfg.rules[0].send_to, ["@nubi"]);
    }

    #[test]
    fn the_overview_tells_ready_busy_and_blocked_apart() {
        let t = TempOrch::with_team("health");
        t.signed_in();
        let db = t.db();
        let mut live = params("look things up");
        live.dry_run = false;
        let run = t.orch.start_team_run(live).unwrap();
        start_child(&db, &run, "nubi");
        for _ in 0..3 {
            t.orch
                .submit_task_headless("tok", "hello", chat("tok", "hello").opts)
                .unwrap();
        }
        let paused = EditBotParams {
            paused: Some(true),
            ..EditBotParams::default()
        };
        t.orch.edit_bot("memo", paused).unwrap();

        let rows = t.orch.team_worker_overview().unwrap();
        let health = |slug: &str| {
            let row = rows.iter().find(|r| r.slug == slug).unwrap();
            row.health.clone()
        };
        assert_eq!(health("jeo"), None, "the host is not a worker");
        let nubi = health("nubi").unwrap();
        assert_eq!(nubi.active, 1);
        assert!(nubi.last_used_at.is_some());
        let tok = health("tok").unwrap();
        assert_eq!((tok.state, tok.active), (WorkerState::Busy, 3));
        assert_eq!(tok.last_used_at, None, "only team work is logged");
        assert_eq!(health("memo").unwrap().state, WorkerState::Blocked);
        assert_eq!(health("kkom").unwrap().state, WorkerState::Ready);
    }

    #[test]
    fn the_owner_answers_and_corrects_an_item() {
        let t = TempOrch::with_team("resolve");
        let db = t.db();
        let run = t.orch.start_team_run(params("look things up")).unwrap();
        let task = start_child(&db, &run, "nubi");
        let resolve = |action| t.orch.resolve_team_item(&run.id, 1, action);
        let conflict = |r: Result<DelegationRun, BotsError>| {
            matches!(r, Err(BotsError::Store(StoreError::Conflict(_))))
        };
        assert!(conflict(resolve(ItemAction::Retry)), "nothing was asked");

        let id = t.orch.show_team_run(&run.id).unwrap().items[0].id;
        let ask = || {
            assert!(db
                .set_item_owner_question(id, Some(OwnerQuestion::OutcomeUnknown))
                .unwrap());
            t.orch.show_team_run(&run.id).unwrap().items[0]
                .state
                .clone()
        };
        db.cancel_task(task.id, None).unwrap();
        db.finish_attempt(id, 1, AttemptOutcome::Uncertain, None, None)
            .unwrap();
        assert_eq!(ask(), "needs_owner");
        let got = resolve(ItemAction::Retry).unwrap();
        assert_eq!(got.items[0].state, "waiting");
        assert_eq!(got.items[0].cleared_attempts, 1);
        assert!(conflict(resolve(ItemAction::Retry)), "second click");
        ask();
        let got = resolve(ItemAction::Done).unwrap();
        assert_eq!(got.items[0].state, "done");

        let label = |slug: &str| t.orch.label_team_item(&run.id, 1, slug);
        assert_eq!(
            label(" kkom ").unwrap().items[0].owner_worker.as_deref(),
            Some("kkom")
        );
        // The host has one name, whichever way it is written.
        for host in ["host", "jeo"] {
            let got = label(host).unwrap();
            assert_eq!(got.items[0].owner_worker.as_deref(), Some("host"));
        }
        assert!(label("ghost").is_err());

        assert!(t.orch.label_team_item(&run.id, 2, "kkom").is_err());
        assert!(t
            .orch
            .resolve_team_item(&run.id, 0, ItemAction::Stop)
            .is_err());
        assert!(matches!(
            t.orch.resolve_team_item("run-none", 1, ItemAction::Stop),
            Err(BotsError::Store(StoreError::DelegationNotFound(_)))
        ));
    }

    #[test]
    fn the_report_counts_corrections_only_from_real_runs() {
        let t = TempOrch::with_team("report");
        let db = t.db();
        let empty = t.orch.team_route_report().unwrap();
        assert_eq!((empty.days, empty.decisions, empty.corrected), (30, 0, 0));

        // Word rules, JEV, note, the owner's correction.
        let cases = [
            ("tok", Some("kkom"), "changed_pick", Some("kkom")),
            ("tok", Some("none"), "outvoted", Some("host")),
            ("tok", Some("tok"), "agreed", Some("tok")),
            ("host", None, "unavailable", Some("host")),
            ("tok", Some("memo"), "changed_pick", None),
        ];
        for dry_run in [false, true] {
            let mut p = params("many jobs");
            p.dry_run = dry_run;
            let run = t.orch.start_team_run(p).unwrap();
            let plan: Vec<NewDelegationItem> = (0..cases.len())
                .map(|i| NewDelegationItem {
                    title: format!("job {i}"),
                    prompt: "do it".into(),
                    ..NewDelegationItem::default()
                })
                .collect();
            let items = db.insert_delegation_items(&run.id, &plan).unwrap();
            for (item, (baseline, pick, note, right)) in items.iter().zip(cases) {
                let route = RouteReason {
                    source: "skills".into(),
                    baseline: Some(baseline.into()),
                    jev: Some(JevRouteEvidence {
                        note: note.into(),
                        pick: pick.map(str::to_string),
                        ..JevRouteEvidence::default()
                    }),
                    ..RouteReason::default()
                };
                db.set_item_route(item.id, "tok", &route).unwrap();
                if let Some(slug) = right {
                    t.orch.label_team_item(&run.id, item.ordinal, slug).unwrap();
                }
            }
            db.update_delegation_state(
                &run.id,
                DelegationState::Planning,
                DelegationState::Failed,
                None,
                None,
            )
            .unwrap();
        }
        let expected = TeamRouteReport {
            days: 30,
            changed_picks: 2,
            corrected: 4,
            rules_right: 2,
            corrected_with_jev: 3,
            jev_right: 3,
            disagreed: 2,
            jev_right_in_disagreement: 2,
            ..TeamRouteReport::default()
        };
        assert_eq!(t.orch.team_route_report().unwrap(), expected);
    }

    #[test]
    fn strict_is_suggested_only_with_enough_evidence() {
        let good = TeamRouteReport {
            decisions: 100,
            unavailable: 4,
            p95_ms: Some(249),
            disagreed: 30,
            jev_right_in_disagreement: 20,
            ..TeamRouteReport::default()
        };
        assert!(deserves_strict(&good));
        let but = |change: fn(&mut TeamRouteReport)| {
            let mut report = good.clone();
            change(&mut report);
            deserves_strict(&report)
        };
        assert!(!but(|r| r.disagreed = 29));
        assert!(!but(|r| r.jev_right_in_disagreement = 19));
        assert!(!but(|r| r.p95_ms = Some(250)));
        assert!(!but(|r| r.p95_ms = None));
        assert!(!but(|r| r.unavailable = 5));
    }

    #[test]
    fn strict_works_like_assist_until_a_model_is_calibrated() {
        use JevRuntimeMode::{Advisory, Enforce, Off, Shadow};
        let t = TempOrch::with_team("jev");
        for (use_jev, mode, effective) in [
            (true, Advisory, Advisory),
            (true, Shadow, Shadow),
            (true, Enforce, Advisory),
            (true, Off, Off),
            (false, Enforce, Off),
        ] {
            let mut cfg = t.orch.team_config().unwrap();
            (cfg.use_jev, cfg.jev_mode) = (use_jev, mode);
            t.orch.save_team_config(cfg, None).unwrap();
            let got = t.orch.team_jev_status().unwrap();
            assert_eq!((got.mode, got.effective), (mode, effective));
            assert_eq!((got.reachable, got.tier), (None, None));
        }
    }
}
