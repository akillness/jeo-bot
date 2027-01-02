//! JEV's side of team routing: one bounded call per decision, what the last call showed, the
//! comparison log and the queue of "watch only" questions.
//!
//! Without an answer the word rules decide, exactly as if JEV were off. The request text
//! goes to the owner's gateway on this machine and nowhere else, and is never stored here.

use crate::team_trouble::TroubleLog;
use crate::{BotOrchestrator, BotsError};
use jeo_bot_agent::worker_router::{is_calibrated_tier, JevUnit, JEV_NONE, JEV_ONE_JOB};
use jeo_bot_jev::{
    jev_route_worker, JevRouter, RouteWorkerAsk, RouteWorkerOption, RouteWorkerUnit,
    ROUTE_WORKER_DEADLINE,
};
use jeo_bot_kg::{JevOpReport, JEV_CHOICE_UNAVAILABLE};
use jeo_bot_types::{
    JevOperation, JevPriorityLane, JevRuntimeMode, LoginRouterSnapshot, RequestShape,
    TeamConfigFile, TeamJevStatus, HOST_TARGET,
};
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// "Watch only" questions that wait for a quiet moment; the oldest is dropped first.
const WATCH_QUEUE_CAP: usize = 16;
/// Comparison rows that wait to be written.
const LOG_QUEUE_CAP: usize = 256;
/// How long a login check that somebody else made may be used.
const LOGINS_MAX_AGE: Duration = Duration::from_secs(60);
/// Fingerprint of a `jev.json` that cannot be read.
const UNREADABLE: &str = "unreadable";

/// Shared by every orchestrator of this process that works on the same home.
#[derive(Default)]
pub(crate) struct TeamHub {
    /// Separate from the router of other JEV uses, so that failed routing calls do not open
    /// their breakers. The one JEV slot is shared.
    pub(crate) router: Mutex<Option<(String, Arc<JevRouter>)>>,
    last_call: Mutex<Option<LastCall>>,
    pub(crate) last_shed: Mutex<bool>,
    watch: Mutex<VecDeque<WatchJob>>,
    log: Mutex<VecDeque<LogRow>>,
    logins: Mutex<Option<(Instant, Arc<LoginRouterSnapshot>)>>,
    troubles: Mutex<TroubleLog>,
    /// Counts what happened to team runs, for the coordinator threads of this process.
    news: Mutex<u64>,
    news_cv: Condvar,
}

impl TeamHub {
    pub(crate) fn troubles(&self) -> MutexGuard<'_, TroubleLog> {
        lock(&self.troubles)
    }

    /// Keep the result of a login check that was made for another reason.
    pub(crate) fn remember_logins(&self, snapshot: &LoginRouterSnapshot) {
        *lock(&self.logins) = Some((Instant::now(), Arc::new(snapshot.clone())));
    }

    /// A login check of the last minute. Routing never starts one itself.
    pub(crate) fn recent_logins(&self) -> Option<Arc<LoginRouterSnapshot>> {
        let guard = lock(&self.logins);
        let (at, snapshot) = guard.as_ref()?;
        (at.elapsed() < LOGINS_MAX_AGE).then(|| Arc::clone(snapshot))
    }

    /// The last login check of this process, however old. Good enough for a hint on a page.
    pub(crate) fn last_logins(&self) -> Option<Arc<LoginRouterSnapshot>> {
        lock(&self.logins).as_ref().map(|(_, s)| Arc::clone(s))
    }
}

impl BotOrchestrator {
    /// A team run may have a next step: let the coordinator look now.
    pub(crate) fn wake_team(&self) {
        let hub = self.runtime_hub();
        let mut news = lock(&hub.team.news);
        *news = news.wrapping_add(1);
        hub.team.news_cv.notify_all();
    }

    /// Wait for `wake_team`, but no longer than `max`. `seen` keeps what the caller already
    /// knows, so a wake during its work is not lost. Returns whether there was news.
    pub(crate) fn wait_for_team(&self, seen: &mut u64, max: Duration) -> bool {
        let hub = self.runtime_hub();
        let known = *seen;
        let (news, _) = hub
            .team
            .news_cv
            .wait_timeout_while(lock(&hub.team.news), max, |news| *news == known)
            .unwrap_or_else(|e| e.into_inner());
        *seen = *news;
        *news != known
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn push_capped<T>(queue: &Mutex<VecDeque<T>>, cap: usize, value: T) {
    let mut queue = lock(queue);
    while queue.len() >= cap {
        queue.pop_front();
    }
    queue.push_back(value);
}

struct LastCall {
    fingerprint: String,
    reachable: bool,
    tier: Option<String>,
    latency_ms: u64,
}

/// One decision JEV was consulted about.
#[derive(Debug, Clone, PartialEq)]
struct LogRow {
    host: String,
    baseline: String,
    jev: String,
    p: f64,
    latency_ms: u64,
    tier: String,
}

/// What to ask, and the picks without JEV that the answer is compared with.
#[derive(Debug, Clone, Default)]
pub(crate) struct TeamQuestion {
    pub(crate) host: String,
    pub(crate) units: Vec<RouteWorkerUnit>,
    /// The units are items of a plan.
    pub(crate) planned: bool,
    /// Also ask whether the request holds several jobs. The word rules think so then.
    pub(crate) parts: bool,
    /// Per unit: slug or `host`.
    pub(crate) baselines: Vec<String>,
}

struct WatchJob {
    question: TeamQuestion,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TeamAnswer {
    /// One per unit of the question; empty `who` when no usable answer came.
    pub(crate) units: Vec<JevUnit>,
    pub(crate) parts: Option<f64>,
}

/// Which options one unit offers JEV.
pub(crate) fn question_unit(text: &str, options: Vec<(String, String)>) -> RouteWorkerUnit {
    RouteWorkerUnit {
        text: text.to_string(),
        options: options
            .into_iter()
            .map(|(slug, about)| RouteWorkerOption { slug, about })
            .collect(),
    }
}

/// `off`, `watch`, `assist` and `strict` are the names on the team page.
pub fn parse_team_jev_mode(raw: &str) -> Result<JevRuntimeMode, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" => Ok(JevRuntimeMode::Off),
        "watch" | "shadow" => Ok(JevRuntimeMode::Shadow),
        "assist" | "advisory" => Ok(JevRuntimeMode::Advisory),
        "strict" | "enforce" => Ok(JevRuntimeMode::Enforce),
        _ => Err("expected off, watch, assist or strict".to_string()),
    }
}

impl BotOrchestrator {
    /// One batched call, 300 ms at most. Every failure looks the same: units without an
    /// answer. `no_cache` measures the model instead of the cache.
    pub(crate) fn ask_team_jev(
        &self,
        question: &TeamQuestion,
        lane: JevPriorityLane,
        no_cache: bool,
    ) -> TeamAnswer {
        let hub = self.runtime_hub();
        let none = |latency_ms| TeamAnswer {
            units: vec![JevUnit::unavailable(latency_ms); question.units.len()],
            parts: None,
        };
        let remember = |fingerprint: String, tier: Option<String>, latency_ms| {
            *lock(&hub.team.last_call) = Some(LastCall {
                fingerprint,
                reachable: tier.is_some(),
                tier,
                latency_ms,
            });
        };
        // A broken jev.json counts as JEV being down.
        let Ok(cfg) = self.load_jev_config() else {
            remember(UNREADABLE.to_string(), None, 0);
            return none(0);
        };
        let (fingerprint, router) = self.team_jev_router(&cfg);
        let ask = RouteWorkerAsk {
            units: &question.units,
            planned: question.planned,
            parts: question.parts,
            lane,
            no_cache,
        };
        match jev_route_worker(&router, &ask, Instant::now() + ROUTE_WORKER_DEADLINE) {
            Ok(answer) => {
                *lock(&hub.team.last_shed) = false;
                let tier = answer.tier.as_str();
                remember(fingerprint, Some(tier.to_string()), answer.latency_ms);
                let unit = |who| JevUnit {
                    who,
                    latency_ms: answer.latency_ms,
                    tier: tier.to_string(),
                    calibrated: is_calibrated_tier(tier),
                };
                TeamAnswer {
                    parts: answer.parts,
                    units: answer.who.into_iter().map(unit).collect(),
                }
            }
            Err(miss) => {
                if miss.not_asked {
                    *lock(&hub.team.last_shed) = true;
                } else {
                    *lock(&hub.team.last_shed) = false;
                    remember(fingerprint, None, miss.latency_ms);
                }
                none(miss.latency_ms)
            }
        }
    }

    /// Queue the comparison rows. They are written later, because the log may be locked by
    /// another process for seconds and a chat waits for this decision.
    pub(crate) fn log_team_answer(&self, question: &TeamQuestion, answer: &TeamAnswer) {
        let hub = self.runtime_hub();
        for row in log_rows(question, answer) {
            push_capped(&hub.team.log, LOG_QUEUE_CAP, row);
        }
    }

    /// "Watch only": ask later, when nobody waits.
    pub(crate) fn watch_team_question(&self, question: TeamQuestion) {
        let hub = self.runtime_hub();
        push_capped(&hub.team.watch, WATCH_QUEUE_CAP, WatchJob { question });
    }

    /// Work for a quiet moment: write the waiting comparison rows and ask one "watch only"
    /// question. Returns whether there was anything to do. Without work it touches no file.
    pub fn run_team_jev_idle_work(&self) -> bool {
        let hub = self.runtime_hub();
        let mut worked = false;
        // The slot stays free while somebody waits for an answer to a chat message.
        if hub.active_interactive_turns.load(Ordering::Acquire) == 0 {
            let job = lock(&hub.team.watch).pop_front();
            if let Some(job) = job {
                let answer = self.ask_team_jev(&job.question, JevPriorityLane::P2, false);
                self.log_team_answer(&job.question, &answer);
                worked = true;
            }
        }
        self.write_team_log() || worked
    }

    /// The log is a statistic, so rows that cannot be written are dropped.
    pub(crate) fn write_team_log(&self) -> bool {
        let hub = self.runtime_hub();
        let rows = std::mem::take(&mut *lock(&hub.team.log));
        if rows.is_empty() {
            return false;
        }
        if let Ok(kg) = self.open_kg() {
            for row in rows {
                let written = kg.record_jev_shadow(
                    &row.host,
                    JevOperation::RouteWorker.as_str(),
                    &row.baseline,
                    &row.jev,
                    row.baseline == row.jev,
                    0,
                    row.latency_ms,
                    row.p,
                    &row.tier,
                );
                if written.is_err() {
                    break;
                }
            }
        }
        true
    }

    /// The routing part of the JEV log.
    pub(crate) fn team_jev_log(&self, days: u32) -> Result<JevOpReport, BotsError> {
        self.write_team_log();
        if !self.home.kg_db_path().exists() {
            return Ok(JevOpReport::default());
        }
        let op = JevOperation::RouteWorker.as_str();
        Ok(self.open_kg()?.jev_shadow_report_for_op(op, days)?)
    }

    /// What JEV does for this team right now. Never asks the gateway.
    pub(crate) fn team_jev_status_of(&self, cfg: &TeamConfigFile) -> TeamJevStatus {
        let hub = self.runtime_hub();
        let fingerprint = self.load_jev_config().map_or_else(
            |_| UNREADABLE.to_string(),
            |c| crate::evolve::jev_fingerprint(&c),
        );
        let guard = lock(&hub.team.last_call);
        // A call to another gateway or model says nothing about this one.
        let last = guard.as_ref().filter(|l| l.fingerprint == fingerprint);
        let tier = last.and_then(|l| l.tier.clone());
        let effective = match cfg.effective_jev_mode() {
            JevRuntimeMode::Enforce if !tier.as_deref().is_some_and(is_calibrated_tier) => {
                JevRuntimeMode::Advisory
            }
            other => other,
        };
        let shed_count = hub.bulkhead.shed_count();
        let unreachable_count = lock(&hub.team.router)
            .as_ref()
            .map_or(0, |(_, r)| r.status_snapshot().unreachable_count);
        let busy = *lock(&hub.team.last_shed) || hub.bulkhead.in_flight_count() > 0;
        let reachable = if busy && last.is_none() {
            None
        } else {
            last.map(|l| l.reachable)
        };
        TeamJevStatus {
            mode: cfg.jev_mode,
            effective,
            reachable,
            tier,
            latency_ms: last.map(|l| l.latency_ms),
            busy,
            shed_count,
            unreachable_count,
        }
    }
}

/// One row per unit. When the plan stands, its units were not routed yet, so the row compares
/// the plan itself.
fn log_rows(question: &TeamQuestion, answer: &TeamAnswer) -> Vec<LogRow> {
    let team = RequestShape::Team.as_str();
    let plan_stands = question.parts && !answer.parts.is_some_and(|p| p <= JEV_ONE_JOB);
    let rows = answer.units.iter().zip(&question.baselines);
    rows.map(|(unit, baseline)| {
        let baseline = if question.parts { team } else { baseline };
        let top = unit
            .who
            .iter()
            .max_by(|a, b| a.1.total_cmp(b.1).then_with(|| b.0.cmp(a.0)));
        let (jev, p) = match top {
            None => (JEV_CHOICE_UNAVAILABLE, 0.0),
            Some(_) if plan_stands => (team, answer.parts.unwrap_or(0.0)),
            Some((slug, p)) if slug == JEV_NONE => (HOST_TARGET, *p),
            Some((slug, p)) => (slug.as_str(), *p),
        };
        LogRow {
            host: question.host.clone(),
            baseline: baseline.to_string(),
            jev: jev.to_string(),
            p,
            latency_ms: unit.latency_ms,
            tier: unit.tier.clone(),
        }
    })
    .collect()
}
