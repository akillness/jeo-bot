//! Routing side of the hosted team: the gate that decides how a chat message is handled, the
//! route preview, the owner's answers and corrections, and the routing report.
//!
//! The signatures are final. Bodies marked "Router track", "Coordinator track" or "JEV track"
//! do the simplest correct thing until those parts land.

use crate::{BotOrchestrator, BotsError, SubmitTaskOptions, TaskExecutor};
use jeo_bot_types::{
    DelegationAttempt, DelegationOrigin, DelegationRun, GateDecision, ItemAction, JevRuntimeMode,
    RequestShape, TaskRecord, TeamConfigFile, TeamJevStatus, TeamRoutePreview, TeamRouteReport,
    TeamWorker, WorkerHealth, WorkerState, HOST_TARGET, MAX_TEAM_REQUEST_CHARS,
};
use std::collections::BTreeMap;

/// `GateDecision.source` while no gate is built in: the host answers, whatever the text says.
pub const GATE_NOT_READY: &str = "not_ready";
/// Days of the JEV log the report covers.
const REPORT_DAYS: u32 = 30;
/// Newest stored runs the report looks at.
const REPORT_RUNS: usize = 200;
/// What JEV answers when no bot fits; the host takes such a request.
const JEV_NONE: &str = "none";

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

impl BotOrchestrator {
    /// Decide whether the host answers a chat message itself, passes it to one worker or
    /// plans team work. Without side effects.
    pub fn decide_team_gate(
        &self,
        text: &str,
        _session_id: Option<&str>,
    ) -> Result<GateDecision, BotsError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(BotsError::InvalidArg("text cannot be empty".to_string()));
        }
        if text.chars().count() > MAX_TEAM_REQUEST_CHARS {
            return Err(BotsError::InvalidArg(format!(
                "text must be at most {MAX_TEAM_REQUEST_CHARS} characters"
            )));
        }
        // Router track: mentions, lists, several jobs, rules, word scores and JEV.
        Ok(GateDecision {
            shape: RequestShape::Direct,
            source: GATE_NOT_READY.to_string(),
            parts: None,
            route: None,
        })
    }

    /// Show how a text would be routed, with the saved settings or with unsaved ones, which
    /// must pass the same checks as a save. Without side effects.
    pub fn preview_team_route(
        &self,
        text: &str,
        config: Option<TeamConfigFile>,
    ) -> Result<TeamRoutePreview, BotsError> {
        let cfg = match config {
            Some(unsaved) => self.checked_team_config(&unsaved)?,
            None => self.team_config()?,
        };
        // Router track: the real gate and choice for `cfg`, asking JEV as in real use.
        let gate = self.decide_team_gate(text, None)?;
        let route = self.score_workers(&cfg, text)?;
        Ok(TeamRoutePreview { route, gate })
    }

    /// Send a chat message to its bot, or start a team run when the bot is the host and the
    /// gate says so. `executor` is `None` when this process runs no tasks itself.
    pub fn submit_chat_or_team(
        &self,
        executor: Option<&TaskExecutor>,
        chat: ChatSubmission,
    ) -> Result<ChatOutcome, BotsError> {
        // Coordinator track: when the chat may be delegated (see `auto_parent` and design
        // 3.2), ask `decide_team_gate` and start a run for `single` and `team`. Until then
        // every message takes the normal chat path.
        let task = match executor {
            Some(exec) => exec.submit_task(&chat.bot_slug, &chat.prompt, chat.opts),
            None => self.submit_task_headless(&chat.bot_slug, &chat.prompt, chat.opts),
        }?;
        Ok(ChatOutcome::Task { task, notice: None })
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
        // JEV track: `decisions`, `unavailable`, `agreed` and `p95_ms` come from the JEV log,
        // and `suggest_strict` needs them. Nothing is logged yet, so they stay empty.
        let mut report = TeamRouteReport {
            days: REPORT_DAYS,
            ..TeamRouteReport::default()
        };
        for run in self.list_team_runs(REPORT_RUNS)? {
            if !run.dry_run {
                count_corrections(&mut report, &run);
            }
        }
        Ok(report)
    }

    /// Whether JEV helps to pick right now. Never asks the gateway.
    pub fn team_jev_status(&self) -> Result<TeamJevStatus, BotsError> {
        let cfg = self.team_config()?;
        // JEV track: `reachable`, `tier` and `latency_ms` of the last routing call. Until a
        // call has shown a calibrated model, strict works like assist.
        let effective = match cfg.effective_jev_mode() {
            JevRuntimeMode::Enforce => JevRuntimeMode::Advisory,
            other => other,
        };
        Ok(TeamJevStatus {
            mode: cfg.jev_mode,
            effective,
            reachable: None,
            tier: None,
            latency_ms: None,
        })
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

/// Router track: rests, cooling and failures in a row, computed from the attempts. This only
/// tells blocked, busy and ready apart. `attempts` holds the newest attempt per worker.
pub(crate) fn simple_health(
    worker: &TeamWorker,
    eligible: bool,
    active: &BTreeMap<String, u32>,
    attempts: &[DelegationAttempt],
) -> WorkerHealth {
    let active = active.get(&worker.slug).copied().unwrap_or(0);
    let last = attempts.iter().find(|a| a.worker_slug == worker.slug);
    WorkerHealth {
        state: if !eligible {
            WorkerState::Blocked
        } else if active >= u32::from(worker.max_parallel) {
            WorkerState::Busy
        } else {
            WorkerState::Ready
        },
        active,
        failures_in_a_row: 0,
        until: None,
        last_used_at: last.map(|a| a.ended_at.unwrap_or(a.started_at)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestrate::tests::{params, start_child, TempOrch};
    use crate::EditBotParams;
    use jeo_bot_store::{NewDelegationItem, StoreError};
    use jeo_bot_types::{
        AttemptOutcome, DelegationState, JevRouteEvidence, OwnerQuestion, RouteMatch, RouteReason,
        RouteRule, WorkerPool,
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
        let saved = t.orch.team_config().unwrap();
        let got = t.orch.preview_team_route("research this", None).unwrap();
        assert_eq!(got.route.candidates[0].slug, "nubi");
        assert_eq!(got.gate.shape, RequestShape::Direct);
        assert_eq!(got.gate.source, GATE_NOT_READY);
        assert_eq!(got.gate, t.orch.decide_team_gate("hi", None).unwrap());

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
