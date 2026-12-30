//! Feeds the pure router (`jeo_bot_agent::worker_router`): reads the roster, the bots, their
//! recent attempts and logins, asks JEV where its mode lets it count, and routes chat
//! messages and planned items.

use crate::orchestrate::worker_status;
use crate::team_coding::CodingChoice;
use crate::team_jev::{question_unit, TeamAnswer, TeamQuestion};
use crate::{BotOrchestrator, BotsError};
use chrono::Utc;
use jeo_bot_agent::worker_router::{
    choose, finish_gate, jev_options, plan_gate, score, stricter_config, worker_health, Card,
    GatePlan, JevUnit, RouteCtx, RoutePick, RouteTarget, Scored, Unit, WorkerNow, AUTO_LANE,
};
use jeo_bot_ai::ProviderKind;
use jeo_bot_policy::extract_room_mentions;
use jeo_bot_store::RECENT_ATTEMPTS_PER_WORKER;
use jeo_bot_types::{
    parse_execution_mode, AccessMode, BotConfig, CliAgentKind, DelegationItem, DelegationRun,
    ExecutionMode, GateDecision, JevPriorityLane, JevRuntimeMode, LoginRouterSnapshot,
    ManagedAccountsFile, RequestShape, RouteReason, TeamConfigFile, TeamPlanner, TeamWorker,
    WorkerState, HOST_TARGET,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::str::FromStr;

pub use jeo_bot_agent::worker_router::TEAM_ROUTE_SETS;

/// A bot whose managed account is not chosen uses the login of the machine.
const SYSTEM_ACCOUNT: &str = "system";
/// A damaged `bot.json` takes that bot out of the team, not the team out of the chat.
const UNREADABLE_BOT: &str = "its settings cannot be read";
/// The Team page knows this reason by its words.
const NO_AI: &str = "no AI is connected";

/// The team as the router sees it at one moment.
pub(crate) struct TeamView {
    pub(crate) cfg: TeamConfigFile,
    /// How each worker is as a whole: one that cannot chat, but can change files, is up.
    pub(crate) now: BTreeMap<String, WorkerNow>,
    /// The same for a planned item, which needs one of the two: chatting or coding.
    chatting: BTreeMap<String, WorkerNow>,
    coding: BTreeMap<String, WorkerNow>,
    /// Starter role whose skills a worker borrows, by slug.
    pub(crate) borrowed: BTreeMap<String, &'static str>,
    cards: Vec<Card>,
    /// What JEV may read about a worker, by slug.
    about: BTreeMap<String, String>,
    host_ready: bool,
    /// Why the AI of the host cannot answer.
    pub(crate) host_problem: Option<&'static str>,
}

impl TeamView {
    fn ctx<'a>(&'a self, mode: JevRuntimeMode, tried: &'a [String]) -> RouteCtx<'a> {
        RouteCtx {
            cfg: &self.cfg,
            now: &self.now,
            host_ready: self.host_ready,
            scores: &[],
            jev: None,
            mode,
            tried,
        }
    }

    /// `ctx` for one planned item.
    fn ctx_of_item<'a>(&'a self, ctx: &RouteCtx<'a>, unit: &Unit) -> RouteCtx<'a> {
        // Without anybody who may change files the item is answered in text.
        let coding = unit.wants_coding == Some(true) && self.coding.values().any(|w| w.may_code);
        RouteCtx {
            now: if coding { &self.coding } else { &self.chatting },
            ..*ctx
        }
    }

    fn mentions(&self, text: &str) -> Vec<String> {
        team_mentions(&self.cfg, text)
    }

    /// The choices for JEV: slug and description of each bot.
    fn options(&self, slugs: &[String]) -> Vec<(String, String)> {
        let about = |slug: &String| self.about.get(slug).cloned().unwrap_or_default();
        slugs.iter().map(|s| (s.clone(), about(s))).collect()
    }

    fn host(&self) -> &str {
        self.cfg.host_slug.as_deref().unwrap_or(HOST_TARGET)
    }

    /// Everybody on the roster who exists is ready. For measuring the word rules.
    fn assume_ready(&mut self) {
        for worker in &self.cfg.workers {
            let Some(now) = self.now.get_mut(&worker.slug) else {
                continue;
            };
            if worker.enabled {
                now.health.state = WorkerState::Ready;
                (now.health.active, now.health.until) = (0, None);
                now.health.last_used_at = None;
            }
        }
        self.host_ready = true;
    }
}

/// The enabled workers a text names, in order. Quotes and code do not count.
fn team_mentions(cfg: &TeamConfigFile, text: &str) -> Vec<String> {
    let enabled = cfg.workers.iter().filter(|w| w.enabled);
    let slugs: Vec<String> = enabled.map(|w| w.slug.clone()).collect();
    extract_room_mentions(text, &slugs, None)
}

/// How JEV may take part in one decision.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum JevUse {
    /// Word rules only.
    Never,
    /// Ask as the settings say, and log it.
    Live,
    /// Ask as in real use, but leave no trace.
    Preview,
    /// Like `Preview`, without the cache, so that the model is measured.
    Measure,
}

pub(crate) struct GateOutcome {
    pub(crate) decision: GateDecision,
    /// Where the text would go if it were one piece of work.
    pub(crate) route: RouteReason,
    /// JEV's answer, when it was asked.
    answer: Option<TeamAnswer>,
}

/// Where a bot's answers come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Backend {
    /// The smart router picks, and fails over by itself.
    Auto,
    Agent(CliAgentKind),
    Api(ProviderKind),
    Unknown,
}

impl Backend {
    fn of(mode: Option<&str>, bot: &BotConfig) -> Self {
        match mode.map(parse_execution_mode) {
            Some(Ok(ExecutionMode::Router { .. })) => Self::Auto,
            Some(Ok(ExecutionMode::Agent { agent, .. })) => Self::Agent(agent),
            Some(Ok(ExecutionMode::Pinned { provider, .. })) => Self::named(&provider),
            Some(Err(_)) => Self::Unknown,
            Some(Ok(ExecutionMode::Auto)) | None => match bot.provider.as_deref() {
                Some(provider) => Self::named(provider),
                None => Self::Auto,
            },
        }
    }

    /// Who changes files when the worker has a coding item.
    fn of_coding(worker: &TeamWorker, bot: &BotConfig) -> Self {
        let choice = CodingChoice::of(worker, bot);
        choice.agent.map_or(Self::Auto, Self::Agent)
    }

    fn named(provider: &str) -> Self {
        match ProviderKind::from_str(provider) {
            Err(_) => Self::Unknown,
            Ok(ProviderKind::Router) => Self::Auto,
            Ok(kind) => kind.cli_agent().map_or(Self::Api(kind), Self::Agent),
        }
    }

    fn lane(self, bot: &BotConfig, accounts: &ManagedAccountsFile) -> String {
        match self {
            Self::Auto | Self::Unknown => AUTO_LANE.to_string(),
            Self::Api(kind) => kind.as_str().to_string(),
            Self::Agent(agent) => format!("{agent}:{}", account_of(agent, bot, accounts)),
        }
    }
}

fn account_of(agent: CliAgentKind, bot: &BotConfig, accounts: &ManagedAccountsFile) -> String {
    let pinned = bot.managed_account.clone().filter(|a| !a.trim().is_empty());
    let active = || {
        let mut list = accounts.accounts.iter();
        list.find(|a| a.agent == agent && a.active)
            .map(|a| a.id.clone())
    };
    pinned
        .or_else(active)
        .unwrap_or_else(|| SYSTEM_ACCOUNT.to_string())
}

/// Reads logins and API keys at most once per decision.
struct ProviderCheck<'a> {
    orch: &'a BotOrchestrator,
    accounts: ManagedAccountsFile,
    logins: Option<std::sync::Arc<LoginRouterSnapshot>>,
    keys: BTreeMap<&'static str, bool>,
}

impl<'a> ProviderCheck<'a> {
    fn new(orch: &'a BotOrchestrator) -> Self {
        Self {
            orch,
            accounts: orch.home.load_accounts_file().unwrap_or_default(),
            logins: orch.runtime_hub().team.recent_logins(),
            keys: BTreeMap::new(),
        }
    }

    /// Why the provider cannot answer. What is not known counts as ready: finding out would
    /// mean starting a login check, and a failed attempt cools the login anyway.
    fn problem(&mut self, backend: Backend, bot: &BotConfig) -> Option<&'static str> {
        match backend {
            Backend::Auto => {
                let (orch, logins) = (self.orch, self.logins.as_deref());
                let missing = || orch.no_ai_connected(logins) == Some(true);
                let ready = *self.keys.entry(AUTO_LANE).or_insert_with(|| !missing());
                (!ready).then_some(NO_AI)
            }
            Backend::Unknown => Some("unknown provider"),
            Backend::Agent(agent) => {
                let logins = self.logins.as_ref()?;
                let status = logins.agents.iter().find(|s| s.agent == agent)?;
                if !status.installed {
                    return Some("its app is not installed");
                }
                // Only the active account was checked.
                let checked = status.active_managed_account.as_deref();
                let account = account_of(agent, bot, &self.accounts);
                let known = checked.unwrap_or(SYSTEM_ACCOUNT) == account;
                (known && !status.logged_in).then_some("sign-in needed")
            }
            Backend::Api(kind) => {
                let needs_key = matches!(
                    kind,
                    ProviderKind::Anthropic
                        | ProviderKind::OpenAi
                        | ProviderKind::Gemini
                        | ProviderKind::OpenRouter
                );
                let orch = self.orch;
                let ready = !needs_key
                    || *self
                        .keys
                        .entry(kind.as_str())
                        .or_insert_with(|| orch.may_have_api_key(kind));
                (!ready).then_some("API key missing")
            }
        }
    }
}

/// How the word rules, and JEV if asked, did on a labelled set.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TeamEvalReport {
    pub total: u32,
    pub right: u32,
    /// The host would answer although a bot was expected. Safe, but no help.
    pub to_host: u32,
    /// Another bot than expected, or a plan where none was expected.
    pub wrong: u32,
    /// Requests JEV was asked about, and those without a usable answer.
    pub jev_asked: u32,
    pub jev_unavailable: u32,
    /// Waiting time for JEV's answers.
    pub jev_p50_ms: Option<u64>,
    pub jev_p95_ms: Option<u64>,
    pub misses: Vec<TeamEvalMiss>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamEvalMiss {
    pub request: String,
    pub expected: String,
    pub got: String,
}

impl BotOrchestrator {
    /// No AI is connected at all, so no bot can take any part.
    pub(crate) fn lacks_ai(&self) -> bool {
        let logins = self.runtime_hub().team.recent_logins();
        self.no_ai_connected(logins.as_deref()) == Some(true)
    }

    /// Look at every roster entry once. `dry_run` work needs no login.
    pub(crate) fn team_view(
        &self,
        cfg: TeamConfigFile,
        dry_run: bool,
    ) -> Result<TeamView, BotsError> {
        let db = self.home.open_db()?;
        let active = db.active_tasks_by_bot()?;
        let attempts = db.recent_attempts(RECENT_ATTEMPTS_PER_WORKER)?;
        let now_secs = Utc::now().timestamp();
        let mut check = ProviderCheck::new(self);
        // Only a planner that is a model can find out that files must change.
        let plans_coding = cfg.planner == TeamPlanner::Llm;
        let mut view = TeamView {
            now: BTreeMap::new(),
            chatting: BTreeMap::new(),
            coding: BTreeMap::new(),
            borrowed: BTreeMap::new(),
            cards: Vec::with_capacity(cfg.workers.len()),
            about: BTreeMap::new(),
            host_ready: false,
            host_problem: None,
            cfg,
        };
        for worker in &view.cfg.workers {
            let slug = &worker.slug;
            let (bot, unreadable) = match self.find_bot(slug) {
                Ok(bot) => (bot, false),
                Err(_) => (None, true),
            };
            let (name, description) = match &bot {
                Some(b) => (b.name.as_str(), b.description.as_str()),
                None => ("", ""),
            };
            let (card, borrowed) = Card::of_worker(worker, name, description);
            view.cards.push(card);
            if let Some(role) = borrowed {
                view.borrowed.insert(slug.clone(), role);
            }
            view.about
                .insert(slug.clone(), about_worker(worker, name, description));

            let (ok, status) = worker_status(worker, bot.as_ref());
            let status = if unreadable { UNREADABLE_BOT } else { status };
            let blocked = (!ok).then(|| status.to_string());
            let writes = |b: &BotConfig| b.access_mode != AccessMode::Readonly;
            let may_code =
                worker.enabled && worker.allow_coding && bot.as_ref().is_some_and(writes);
            let mut entry = |backend: fn(&TeamWorker, &BotConfig) -> Backend| {
                let mut blocked = blocked.clone();
                let mut lane = AUTO_LANE.to_string();
                if let Some(bot) = &bot {
                    let backend = backend(worker, bot);
                    lane = backend.lane(bot, &check.accounts);
                    if blocked.is_none() && !dry_run {
                        blocked = check.problem(backend, bot).map(str::to_string);
                    }
                }
                WorkerNow {
                    health: worker_health(
                        worker,
                        &lane,
                        active.get(slug).copied().unwrap_or(0),
                        blocked.is_some(),
                        view.cfg.outlier,
                        &attempts,
                        now_secs,
                    ),
                    may_code,
                    blocked: blocked.unwrap_or_default(),
                }
            };
            let chatting = entry(|worker, bot| Backend::of(worker.mode.as_deref(), bot));
            let coding = if may_code {
                entry(Backend::of_coding)
            } else {
                chatting.clone()
            };
            let is_out = |w: &WorkerNow| w.health.state == WorkerState::Blocked;
            let as_coder = plans_coding && is_out(&chatting) && !is_out(&coding);
            let whole = if as_coder { &coding } else { &chatting };
            view.now.insert(slug.clone(), whole.clone());
            view.chatting.insert(slug.clone(), chatting);
            view.coding.insert(slug.clone(), coding);
        }
        if let Some(slug) = &view.cfg.host_slug {
            let host = self.find_bot(slug).ok().flatten();
            view.host_ready = host.is_some_and(|host| {
                let backend = Backend::of(None, &host);
                if !dry_run {
                    view.host_problem = check.problem(backend, &host);
                }
                !host.paused && view.host_problem.is_none()
            });
        }
        Ok(view)
    }

    /// `false` only when a direct call would certainly fail for lack of a key.
    pub(crate) fn may_have_api_key(&self, kind: ProviderKind) -> bool {
        let provider = kind.as_str();
        match self.ai.resolve_api_provider_runtime(provider, None, None) {
            Ok((None, _, _)) => {
                // A route of the smart router may bring its own key.
                let routes = self.home.load_router_config().ok().flatten();
                routes.is_some_and(|cfg| {
                    cfg.routes
                        .iter()
                        .any(|r| r.enabled && r.provider == provider && r.api_key_env.is_some())
                })
            }
            _ => true,
        }
    }

    /// The login or account an attempt of this worker runs on: `<agent>:<account>`, a
    /// provider name, or `auto`. Store it with the attempt; health is computed from the same
    /// name.
    pub fn worker_lane(&self, worker: &TeamWorker, bot: &BotConfig, coding: bool) -> String {
        let accounts = self.home.load_accounts_file().unwrap_or_default();
        let backend = if coding {
            Backend::of_coding(worker, bot)
        } else {
            Backend::of(worker.mode.as_deref(), bot)
        };
        backend.lane(bot, &accounts)
    }

    /// The whole gate for one chat message.
    pub(crate) fn run_team_gate(
        &self,
        view: &TeamView,
        text: &str,
        jev_use: JevUse,
    ) -> Result<GateOutcome, BotsError> {
        let mode = match (jev_use, view.cfg.effective_jev_mode()) {
            (JevUse::Never, _) => JevRuntimeMode::Off,
            // Measuring asks JEV even if the team does not use it (yet).
            (JevUse::Measure, JevRuntimeMode::Off | JevRuntimeMode::Shadow) => {
                JevRuntimeMode::Advisory
            }
            (_, mode) => mode,
        };
        let ctx = view.ctx(mode, &[]);
        let mentions = view.mentions(text);
        let plan = plan_gate(&ctx, &view.cards, text, &mentions);
        let answer = self.ask_about_request(view, &ctx, &plan, jev_use);
        let ctx = RouteCtx {
            jev: answer.as_ref().and_then(|a| a.units.first()),
            ..ctx
        };
        let parts = answer.as_ref().and_then(|a| a.parts);
        let decision = finish_gate(&ctx, &plan, parts);
        let route = match &decision.route {
            Some(route) => route.clone(),
            None => {
                let ctx = RouteCtx {
                    scores: &plan.scores,
                    ..ctx
                };
                choose(&ctx, &plan.unit).reason
            }
        };
        Ok(GateOutcome {
            decision,
            route,
            answer,
        })
    }

    /// Ask JEV about a chat message. In "watch only" the question waits for a quiet moment
    /// and there is no answer.
    fn ask_about_request(
        &self,
        view: &TeamView,
        ctx: &RouteCtx<'_>,
        plan: &GatePlan,
        jev_use: JevUse,
    ) -> Option<TeamAnswer> {
        if plan.ask.is_empty() || ctx.mode == JevRuntimeMode::Off {
            return None;
        }
        let words_only = RouteCtx {
            scores: &plan.scores,
            mode: JevRuntimeMode::Off,
            ..*ctx
        };
        let question = TeamQuestion {
            host: view.host().to_string(),
            units: vec![question_unit(&plan.unit.text, view.options(&plan.ask))],
            planned: false,
            parts: plan.ask_parts,
            baselines: vec![baseline_name(&choose(&words_only, &plan.unit))],
        };
        self.consult(question, ctx.mode, jev_use)
    }

    fn consult(
        &self,
        question: TeamQuestion,
        mode: JevRuntimeMode,
        jev_use: JevUse,
    ) -> Option<TeamAnswer> {
        if mode == JevRuntimeMode::Shadow {
            if jev_use == JevUse::Live {
                self.watch_team_question(question);
            }
            return None;
        }
        let no_cache = jev_use == JevUse::Measure;
        let answer = self.ask_team_jev(&question, JevPriorityLane::P1, no_cache);
        if jev_use == JevUse::Live {
            self.log_team_answer(&question, &answer);
        }
        Some(answer)
    }

    /// Route every item of a fresh plan, in their order, asking JEV once for all of them. The
    /// result is what the run card shows; `route_team_item` decides again before each attempt.
    /// Store each reason with `set_item_route`: it carries JEV's answer for later attempts.
    pub fn route_team_plan(&self, run: &DelegationRun) -> Result<Vec<RoutePick>, BotsError> {
        let view = self.run_view(run)?;
        let mode = run_jev_mode(&view, run);
        let ctx = view.ctx(mode, &[]);
        let mut jobs: Vec<ItemJob> = run
            .items
            .iter()
            .map(|item| ItemJob::new(&view, run, item))
            .collect();

        let mut asked = Vec::new();
        let mut question = TeamQuestion {
            host: view.host().to_string(),
            planned: run.items.len() > 1,
            ..TeamQuestion::default()
        };
        for (i, job) in jobs.iter().enumerate() {
            let ctx = view.ctx_of_item(&ctx, &job.unit);
            let options = jev_options(&ctx, &job.unit);
            // The gate has already asked about a run of one item.
            if job.jev.is_some() || options.is_empty() {
                continue;
            }
            let words_only = RouteCtx {
                scores: &job.scores,
                mode: JevRuntimeMode::Off,
                ..ctx
            };
            asked.push(i);
            question
                .units
                .push(question_unit(&job.unit.text, view.options(&options)));
            question
                .baselines
                .push(baseline_name(&choose(&words_only, &job.unit)));
        }
        if !asked.is_empty() {
            let answer = self.consult(question, mode, JevUse::Live);
            for (i, unit) in asked.iter().zip(answer.into_iter().flat_map(|a| a.units)) {
                jobs[*i].jev = Some(unit);
            }
            self.write_team_log();
        }
        let choose = |job: &ItemJob| job.choose(&view.ctx_of_item(&ctx, &job.unit));
        Ok(jobs.iter().map(choose).collect())
    }

    /// Choose the bot for the next attempt at an item, with today's team, health and rights.
    /// Bots that were tried before are out, until the owner says "try again". JEV is not
    /// asked; its answer from planning counts for the bots that are left.
    pub fn route_team_item(
        &self,
        run: &DelegationRun,
        item: &DelegationItem,
    ) -> Result<RoutePick, BotsError> {
        let view = self.run_view(run)?;
        let tried: Vec<String> = self
            .home
            .open_db()?
            .list_delegation_attempts(&run.id)?
            .into_iter()
            .filter(|a| a.item_id == item.id && a.attempt > item.cleared_attempts)
            .map(|a| a.worker_slug)
            .collect();
        let ctx = view.ctx(run_jev_mode(&view, run), &tried);
        let job = ItemJob::new(&view, run, item);
        Ok(job.choose(&view.ctx_of_item(&ctx, &job.unit)))
    }

    /// The team a run works with: its own settings or today's, whichever is stricter.
    fn run_view(&self, run: &DelegationRun) -> Result<TeamView, BotsError> {
        let mut cfg = stricter_config(&run.config, &self.team_config()?);
        cfg.host_slug = Some(run.host_slug.clone());
        self.team_view(cfg, run.dry_run)
    }

    /// Run a labelled set (`TEAM_ROUTE_SETS`, or a file in the same format) through the gate
    /// of this team, as if every bot were free. Nothing is stored.
    pub fn evaluate_team_routes(
        &self,
        set: &str,
        use_jev: bool,
    ) -> Result<TeamEvalReport, BotsError> {
        let mut view = self.team_view(self.team_config()?, true)?;
        view.assume_ready();
        let jev_use = if use_jev {
            JevUse::Measure
        } else {
            JevUse::Never
        };
        let mut report = TeamEvalReport::default();
        let mut times = Vec::new();
        for (expected, request) in set.lines().filter_map(|l| l.split_once('\t')) {
            let request = request.replace("\\n", "\n");
            let outcome = self.run_team_gate(&view, &request, jev_use)?;
            if let Some(unit) = outcome.answer.as_ref().and_then(|a| a.units.first()) {
                report.jev_asked += 1;
                if unit.who.is_empty() {
                    report.jev_unavailable += 1;
                } else {
                    times.push(unit.latency_ms);
                }
            }
            let got = outcome.destination();
            report.total += 1;
            if expected.split('|').any(|e| e.trim() == got) {
                report.right += 1;
                continue;
            }
            if got == HOST_TARGET {
                report.to_host += 1;
            } else {
                report.wrong += 1;
            }
            report.misses.push(TeamEvalMiss {
                request,
                expected: expected.to_string(),
                got,
            });
        }
        if report.total == 0 {
            return Err(BotsError::InvalidArg(
                "the set has no lines of the form <expected bot><tab><request>".to_string(),
            ));
        }
        times.sort_unstable();
        let rank = |pct: usize| {
            let at = (times.len() * pct).div_ceil(100);
            at.checked_sub(1).map(|i| times[i])
        };
        (report.jev_p50_ms, report.jev_p95_ms) = (rank(50), rank(95));
        Ok(report)
    }
}

impl GateOutcome {
    /// `host`, `team` or the slug of the bot.
    fn destination(&self) -> String {
        let decision = &self.decision;
        let picked = decision.route.as_ref().and_then(|r| r.candidates.first());
        match decision.shape {
            RequestShape::Direct => HOST_TARGET.to_string(),
            // The bot was found; it only needs a plan first because files may change.
            RequestShape::Team if decision.source != "may_change_files" => {
                RequestShape::Team.as_str().to_string()
            }
            _ => picked.map_or(HOST_TARGET.to_string(), |c| c.slug.clone()),
        }
    }
}

fn baseline_name(pick: &RoutePick) -> String {
    match &pick.target {
        RouteTarget::Worker(slug) => slug.clone(),
        RouteTarget::Host | RouteTarget::Nobody => HOST_TARGET.to_string(),
    }
}

/// Dry runs never call the gateway.
fn run_jev_mode(view: &TeamView, run: &DelegationRun) -> JevRuntimeMode {
    if run.dry_run {
        JevRuntimeMode::Off
    } else {
        view.cfg.effective_jev_mode()
    }
}

/// "title - use when", or name and description of a bot whose card is empty.
fn about_worker(worker: &TeamWorker, name: &str, description: &str) -> String {
    let join = |a: &str, b: &str| {
        let parts: Vec<&str> = [a.trim(), b.trim()]
            .into_iter()
            .filter(|p| !p.is_empty())
            .collect();
        parts.join(" - ")
    };
    let card = join(&worker.title, &worker.use_when);
    if card.is_empty() {
        join(name, description)
    } else {
        card
    }
}

/// The bot the owner named for an item. Only the owner's own words can name a bot; what a
/// model wrote is a suggestion.
pub(crate) fn named_by_owner(run: &DelegationRun, item: &DelegationItem) -> Option<String> {
    let named = team_mentions(&run.config, &run.request);
    match named.as_slice() {
        [] => None,
        [one] => Some(one.clone()),
        _ => item.suggested_worker.clone().filter(|s| named.contains(s)),
    }
}

/// One item of a run, ready for `choose`.
struct ItemJob {
    unit: Unit,
    scores: Vec<Scored>,
    jev: Option<JevUnit>,
}

impl ItemJob {
    fn new(view: &TeamView, run: &DelegationRun, item: &DelegationItem) -> Self {
        let mention = named_by_owner(run, item);
        // For a plan of one item the owner's request counts, not the model's wording, so that
        // a rule that matched at the gate still matches.
        let text = if run.items.len() <= 1 {
            run.request.clone()
        } else {
            format!("{}: {}", item.title, item.prompt)
        };
        let unit = Unit {
            text,
            skills: item.skills.clone(),
            wants_coding: Some(item.wants_coding),
            suggested: item.suggested_worker.clone(),
            mention,
        };
        let at_gate = || {
            let gate = run.gate.as_ref().filter(|_| run.items.len() <= 1)?;
            gate.route.as_ref()?.jev.as_ref()
        };
        let known = item.route.as_ref().and_then(|r| r.jev.as_ref());
        Self {
            scores: score(&view.cards, &unit.text, &unit.skills),
            jev: known.or_else(at_gate).map(JevUnit::from_evidence),
            unit,
        }
    }

    fn choose(&self, ctx: &RouteCtx<'_>) -> RoutePick {
        let ctx = RouteCtx {
            scores: &self.scores,
            jev: self.jev.as_ref(),
            ..*ctx
        };
        choose(&ctx, &self.unit)
    }
}

#[cfg(test)]
mod tests;
