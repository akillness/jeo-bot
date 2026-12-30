//! Which bot of the hosted team gets a request or a planned item, and why.
//!
//! Pure functions: the caller reads the settings, the bots and their recent attempts, and
//! asks JEV. The same inputs always give the same pick. Rules and scores route work; they
//! never grant anything.

mod words;

pub use words::{
    bots_by_part, drop_negated, has_content_words, is_small_talk, list_items, request_lang, score,
    Card, Scored, GATE, NEAR_TIE,
};

pub use jeo_bot_jev::JEV_NONE;
use jeo_bot_types::{
    AttemptOutcome, DelegationAttempt, GateDecision, JevRouteEvidence, JevRuntimeMode,
    OutlierPolicy, RequestShape, RouteMatch, RouteReason, RouteRule, TeamApproval, TeamConfigFile,
    TeamPlanner, TeamRouting, TeamWorker, WorkerHealth, WorkerPool, WorkerScore, WorkerState,
    HOST_TARGET, MAX_OUTLIER_REST_SECS, TEAM_POOL,
};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// The most JEV can add to a bot. Too little to pass a bot whose skill is the job itself
/// (0.667, less the tie band) for one that no word speaks for; a bot with a match of its own
/// can win.
pub const JEV_WEIGHT: f64 = 0.50;
/// The most "nobody fits" can raise `GATE`. 0.60 stays below that same 0.667.
pub const JEV_NONE_WEIGHT: f64 = 0.30;
/// JEV may drop a plan when it thinks this or less that the request holds several jobs.
pub const JEV_ONE_JOB: f64 = 0.20;
/// Lead over the second option that a verdict needs.
pub const JEV_MARGIN: f64 = 0.12;
/// What the planner's suggestion is worth at least: a plain match. `NEAR_TIE` comes on top.
pub const SUGGESTED_FIT: f64 = 0.50;
/// The lane of a bot in router mode. That router fails over by itself, so it never cools.
pub const AUTO_LANE: &str = "auto";
/// Requests with fewer telling words are not worth asking JEV about.
const MIN_CONTENT_WORDS: usize = 2;

/// Values of `RouteReason.flags`.
pub const FLAG_REROUTED: &str = "rerouted";
pub const FLAG_CODING_AS_TEXT: &str = "coding_as_text";
pub const FLAG_PANIC: &str = "panic";
pub const FLAG_UNKNOWN_SUGGESTION: &str = "unknown_suggestion";
pub const FLAG_NOBODY: &str = "nobody";

/// The hand-labelled requests the router is measured with: name and tab-separated text,
/// expected bot first (`|` = either is fine, `\n` = line break).
pub const TEAM_ROUTE_SETS: [(&str, &str); 3] = [
    ("A", include_str!("../tests/data/team_routes_a.tsv")),
    ("B", include_str!("../tests/data/team_routes_b.tsv")),
    ("C", include_str!("../tests/data/team_routes_c.tsv")),
];

/// One roster entry as it is right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerNow {
    pub health: WorkerHealth,
    /// The roster allows coding and the bot may write. False while it is switched off.
    pub may_code: bool,
    /// Why it cannot work, in words for the owner; empty unless it is blocked.
    pub blocked: String,
}

/// Rest and cooling of one worker. `attempts` are the recent ones of all workers, newest
/// first; open ones count only for `last_used_at`. `active` counts queued and running tasks.
pub fn worker_health(
    worker: &TeamWorker,
    lane: &str,
    active: u32,
    blocked: bool,
    policy: OutlierPolicy,
    attempts: &[DelegationAttempt],
    now: i64,
) -> WorkerHealth {
    let mine = || attempts.iter().filter(|a| a.worker_slug == worker.slug);
    // Only answers say something about the bot itself, so other outcomes are skipped.
    let bad_ends: Vec<i64> = mine()
        .filter(|a| {
            matches!(
                a.outcome,
                Some(AttemptOutcome::Ok | AttemptOutcome::BadResult)
            )
        })
        .take_while(|a| a.outcome == Some(AttemptOutcome::BadResult))
        .map(|a| a.ended_at.unwrap_or(a.started_at))
        .collect();
    let bad = bad_ends.len() as u32;
    let limit = u32::from(policy.failures);
    let rest = (limit > 0 && bad >= limit).then(|| {
        let secs = i64::from(policy.rest_secs) * i64::from(bad - limit + 1);
        bad_ends[0] + secs.min(i64::from(MAX_OUTLIER_REST_SECS))
    });
    let cooling = attempts
        .iter()
        .filter(|a| lane != AUTO_LANE && a.lane == lane)
        .filter_map(|a| a.cool_until)
        .max();
    let rest = rest.filter(|until| *until > now);
    let cooling = cooling.filter(|until| *until > now);
    let state = if blocked {
        WorkerState::Blocked
    } else if rest.is_some() {
        WorkerState::Resting
    } else if cooling.is_some() {
        WorkerState::Cooling
    } else if active >= u32::from(worker.max_parallel) {
        WorkerState::Busy
    } else {
        WorkerState::Ready
    };
    WorkerHealth {
        state,
        active,
        failures_in_a_row: bad,
        until: rest.max(cooling),
        last_used_at: mine().map(|a| a.ended_at.unwrap_or(a.started_at)).next(),
    }
}

/// What needs one bot: a whole request, or one planned item.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Unit {
    pub text: String,
    /// Skills the planner named.
    pub skills: Vec<String>,
    /// `None` at the gate, where nobody knows yet whether files must change.
    pub wants_coding: Option<bool>,
    /// The planner's suggestion. Never more than a hint, because a model wrote it.
    pub suggested: Option<String>,
    /// The bot the owner named.
    pub mention: Option<String>,
}

fn rule_matches(when: &RouteMatch, unit: &Unit) -> bool {
    let text = unit.text.to_lowercase();
    let has = |term: &String| contains_term(&text, &term.to_lowercase());
    let named = |s: &String| unit.skills.iter().any(|x| x.eq_ignore_ascii_case(s)) || has(s);
    (when.keywords.is_empty() || when.keywords.iter().any(has))
        && (when.skills.is_empty() || when.skills.iter().any(named))
        && when
            .wants_coding
            .is_none_or(|w| unit.wants_coding == Some(w))
        && when.lang.is_none_or(|l| l == request_lang(&unit.text))
}

/// English terms match whole words. Korean ones match anywhere, because particles are written
/// without a space.
fn contains_term(text: &str, term: &str) -> bool {
    if term.is_empty() {
        return false;
    }
    let joins = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    text.match_indices(term).any(|(at, found)| {
        !term.is_ascii()
            || !(joins(text[..at].chars().next_back())
                || joins(text[at + found.len()..].chars().next()))
    })
}

/// JEV's answer about one unit, by slug plus `none`. Empty `who` = asked, but no usable
/// answer came.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct JevUnit {
    pub who: BTreeMap<String, f64>,
    pub latency_ms: u64,
    pub tier: String,
    /// The answering model is known to be calibrated.
    pub calibrated: bool,
}

impl JevUnit {
    pub fn unavailable(latency_ms: u64) -> Self {
        Self {
            latency_ms,
            ..Self::default()
        }
    }

    /// The answer as it was stored with an item; it serves every later attempt.
    pub fn from_evidence(evidence: &JevRouteEvidence) -> Self {
        Self {
            who: evidence.who.clone(),
            latency_ms: evidence.latency_ms,
            tier: evidence.tier.clone(),
            calibrated: is_calibrated_tier(&evidence.tier),
        }
    }

    fn p(&self, slug: &str) -> f64 {
        self.who.get(slug).copied().unwrap_or(0.0)
    }

    /// For a bot. One that is called "none" was never offered.
    fn p_of_bot(&self, slug: &str) -> f64 {
        if slug == JEV_NONE {
            0.0
        } else {
            self.p(slug)
        }
    }
}

pub fn is_calibrated_tier(tier: &str) -> bool {
    matches!(tier, "local_calibrated" | "validated")
}

/// How much one JEV answer counts.
#[derive(Debug, Clone, PartialEq)]
enum JevWeight {
    Nothing,
    /// Adds to the scores.
    Points,
    /// Names the bot, or `none`.
    Verdict,
}

struct JevView<'a> {
    weight: JevWeight,
    top: &'a str,
    p: f64,
    margin: f64,
}

/// Judge an answer by the options that are still open: `none` and those `is_open` names. A
/// bot that was tried or went to rest since JEV was asked no longer stands in the way of the
/// second best. `None` = no usable answer came.
fn weigh_jev<'j>(
    jev: &'j JevUnit,
    mode: JevRuntimeMode,
    min_p: f64,
    is_open: impl Fn(&str) -> bool,
) -> Option<JevView<'j>> {
    let mut ranked: Vec<(&str, f64)> = jev.who.iter().map(|(k, p)| (k.as_str(), *p)).collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    let &(first, first_p) = ranked.first()?;
    ranked.retain(|(slug, _)| *slug == JEV_NONE || is_open(slug));
    let (top, p) = match ranked.first() {
        Some(&(top, p)) if top == first || p >= min_p => (top, p),
        _ => {
            return Some(JevView {
                weight: JevWeight::Nothing,
                top: first,
                p: first_p,
                margin: 0.0,
            })
        }
    };
    let margin = p - ranked.get(1).map_or(0.0, |second| second.1);
    let weight = match mode {
        JevRuntimeMode::Off | JevRuntimeMode::Shadow => JevWeight::Nothing,
        _ if p < min_p => JevWeight::Nothing,
        JevRuntimeMode::Enforce if jev.calibrated && margin >= JEV_MARGIN => JevWeight::Verdict,
        JevRuntimeMode::Enforce | JevRuntimeMode::Advisory => JevWeight::Points,
    };
    Some(JevView {
        weight,
        top,
        p,
        margin,
    })
}

/// Everything `choose` looks at besides the unit.
#[derive(Debug, Clone, Copy)]
pub struct RouteCtx<'a> {
    pub cfg: &'a TeamConfigFile,
    /// By slug. A roster entry that is missing here cannot work.
    pub now: &'a BTreeMap<String, WorkerNow>,
    /// The host bot exists, is not paused and its provider is ready.
    pub host_ready: bool,
    /// Result of `score` for the unit.
    pub scores: &'a [Scored],
    pub jev: Option<&'a JevUnit>,
    pub mode: JevRuntimeMode,
    /// Bots already used for this item, the host included.
    pub tried: &'a [String],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteTarget {
    Worker(String),
    Host,
    Nobody,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RoutePick {
    pub target: RouteTarget,
    /// Files may change: the unit wants it and the chosen bot is allowed to. Such work still
    /// waits for the owner's confirmation.
    pub coding: bool,
    pub reason: RouteReason,
}

/// Where a chain of targets leads first.
enum Stop<'a> {
    Host,
    Pool {
        pool: Cow<'a, WorkerPool>,
        /// Members that can take work now, least busy first.
        members: Vec<&'a str>,
    },
}

impl<'a> RouteCtx<'a> {
    fn state(&self, slug: &str) -> WorkerState {
        self.now
            .get(slug)
            .map_or(WorkerState::Blocked, |w| w.health.state)
    }

    fn is_tried(&self, slug: &str) -> bool {
        self.tried.iter().any(|t| t == slug)
    }

    fn is_usable(&self, slug: &str) -> bool {
        self.state(slug) != WorkerState::Blocked && !self.is_tried(slug)
    }

    fn is_up(&self, slug: &str) -> bool {
        matches!(self.state(slug), WorkerState::Ready | WorkerState::Busy)
    }

    fn may_code(&self, slug: &str) -> bool {
        self.now.get(slug).is_some_and(|w| w.may_code)
    }

    fn scored(&self, slug: &str) -> Option<&Scored> {
        self.scores.iter().find(|s| s.slug == slug)
    }

    fn fit(&self, slug: &str) -> f64 {
        self.scored(slug).map_or(0.0, |s| s.fit)
    }

    fn host_name(&self) -> &str {
        self.cfg.host_slug.as_deref().unwrap_or(HOST_TARGET)
    }

    /// The unit asks for file changes and somebody on the roster may make them. Otherwise it
    /// is answered in text.
    fn runs_as_coding(&self, unit: &Unit) -> bool {
        unit.wants_coding == Some(true) && self.cfg.workers.iter().any(|w| self.may_code(&w.slug))
    }

    fn host_ok(&self, coding: bool) -> bool {
        self.host_ready
            && !coding
            && !self.is_tried(HOST_TARGET)
            && !self.is_tried(self.host_name())
    }

    /// The first of the owner's rules that matches.
    fn rule(&self, unit: &Unit) -> Option<&'a RouteRule> {
        self.cfg
            .rules
            .iter()
            .find(|r| r.enabled && rule_matches(&r.when, unit))
    }

    fn chain(&self, rule: Option<&'a RouteRule>) -> Vec<&'a str> {
        let mut chain: Vec<&str> = match rule {
            Some(r) => r.send_to.iter().map(String::as_str).collect(),
            None => vec![TEAM_POOL],
        };
        if self.cfg.fallback_to_host && !chain.contains(&HOST_TARGET) {
            chain.push(HOST_TARGET);
        }
        chain
    }

    /// `None` for a group that does not exist (validation prevents it).
    fn pool(&self, target: &str) -> Option<Cow<'a, WorkerPool>> {
        if let Some(slug) = target.strip_prefix('@') {
            return Some(Cow::Owned(WorkerPool {
                workers: vec![slug.to_string()],
                lb: TeamRouting::LeastBusy,
                ..WorkerPool::default()
            }));
        }
        if target == TEAM_POOL {
            return Some(Cow::Owned(WorkerPool {
                name: TEAM_POOL.to_string(),
                workers: self.cfg.workers.iter().map(|w| w.slug.clone()).collect(),
                lb: self.cfg.routing,
                max_parallel: self.cfg.max_parallel,
            }));
        }
        self.cfg
            .pools
            .iter()
            .find(|p| p.name == target)
            .map(Cow::Borrowed)
    }

    /// Members that may take the unit at all; a rest or cool-down does not matter here.
    fn usable_members(&self, pool: &WorkerPool, coding: bool) -> Vec<&'a str> {
        let mut out: Vec<&str> = Vec::with_capacity(pool.workers.len());
        for slug in &pool.workers {
            // Roster entries outlive the borrowed pool, and a member has to be one anyway.
            let Some(worker) = self.cfg.worker(slug) else {
                continue;
            };
            if self.is_usable(slug) && (!coding || self.may_code(slug)) {
                out.push(&worker.slug);
            }
        }
        out
    }

    fn stop(&self, target: &str, coding: bool) -> Option<Stop<'a>> {
        if target == HOST_TARGET {
            return self.host_ok(coding).then_some(Stop::Host);
        }
        let pool = self.pool(target)?;
        let mut members = self.usable_members(&pool, coding);
        members.retain(|slug| self.is_up(slug));
        members.sort_by(|a, b| {
            let (x, y) = (self.order(a), self.order(b));
            x.cmp(&y)
                .then_with(|| self.fit(b).total_cmp(&self.fit(a)))
                .then_with(|| a.cmp(b))
        });
        (!members.is_empty()).then_some(Stop::Pool { pool, members })
    }

    /// Fewest tasks first, then the higher priority, then the longest idle. A suggestion of
    /// the planner goes before the last of them (`Vote::best`).
    fn order(&self, slug: &str) -> (u32, u8, i64) {
        let priority = self.cfg.worker(slug).map_or(0, |w| w.priority);
        let health = self.now.get(slug).map(|w| &w.health);
        (
            health.map_or(0, |h| h.active),
            u8::MAX - priority,
            health.and_then(|h| h.last_used_at).unwrap_or(0),
        )
    }

    fn candidates(&self, coding: bool) -> Vec<WorkerScore> {
        let mut out: Vec<WorkerScore> = self
            .cfg
            .workers
            .iter()
            .map(|w| {
                let slug = &w.slug;
                WorkerScore {
                    slug: slug.clone(),
                    score: self.fit(slug),
                    eligible: self.is_usable(slug)
                        && self.is_up(slug)
                        && (!coding || self.may_code(slug)),
                    reason: self.candidate_reason(slug, coding),
                }
            })
            .collect();
        out.sort_by(|a, b| {
            (b.eligible.cmp(&a.eligible))
                .then(b.score.total_cmp(&a.score))
                .then_with(|| a.slug.cmp(&b.slug))
        });
        out
    }

    fn candidate_reason(&self, slug: &str, coding: bool) -> String {
        let Some(worker) = self.now.get(slug) else {
            return "bot no longer exists".to_string();
        };
        if self.is_tried(slug) {
            return "already tried".to_string();
        }
        if coding && !worker.may_code && worker.health.state != WorkerState::Blocked {
            return NO_FILE_CHANGES.to_string();
        }
        describe_state(worker)
    }
}

/// The state of a bot that a coding part cannot go to, in words for the owner.
pub const NO_FILE_CHANGES: &str = "may not change files";

/// The state of a worker in words for the owner.
pub fn describe_state(worker: &WorkerNow) -> String {
    match worker.health.state {
        WorkerState::Blocked if !worker.blocked.is_empty() => worker.blocked.clone(),
        WorkerState::Blocked => "cannot work right now".to_string(),
        WorkerState::Resting => "resting after bad results".to_string(),
        WorkerState::Cooling => "its login had trouble, waiting a little".to_string(),
        WorkerState::Busy => "busy".to_string(),
        WorkerState::Ready => "ready".to_string(),
    }
}

/// The bots JEV may choose from for this unit; empty when it should not be asked.
pub fn jev_options(ctx: &RouteCtx<'_>, unit: &Unit) -> Vec<String> {
    let active = matches!(
        ctx.mode,
        JevRuntimeMode::Shadow | JevRuntimeMode::Advisory | JevRuntimeMode::Enforce
    );
    if !active || unit.mention.is_some() || !has_content_words(&unit.text, MIN_CONTENT_WORDS) {
        return Vec::new();
    }
    let coding = ctx.runs_as_coding(unit);
    let first = ctx
        .chain(ctx.rule(unit))
        .into_iter()
        .find_map(|target| ctx.stop(target, coding));
    match first {
        Some(Stop::Pool { pool, members }) if pool.lb == TeamRouting::Auto => members
            .into_iter()
            .filter(|slug| *slug != JEV_NONE)
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

/// Choose a bot for one unit: the owner's mention, then the owner's rules, then the whole
/// team, then the host.
pub fn choose(ctx: &RouteCtx<'_>, unit: &Unit) -> RoutePick {
    choose_from(ctx, unit, ctx.rule(unit), true)
}

/// The pick the owner was shown for an item, as long as that bot may take the item and is free
/// now. Groups that share by load or in turns choose afresh at every start.
pub fn keep_shown(
    ctx: &RouteCtx<'_>,
    unit: &Unit,
    shown: &str,
    reason: &RouteReason,
) -> Option<RoutePick> {
    let coding = ctx.runs_as_coding(unit);
    let as_text = reason.flags.iter().any(|f| f == FLAG_CODING_AS_TEXT);
    if unit.mention.is_some() || as_text != (unit.wants_coding == Some(true) && !coding) {
        return None;
    }
    let is_host = shown == ctx.host_name();
    let takes_turns = |target: &str| {
        if target == HOST_TARGET || is_host {
            let same = is_host && target == HOST_TARGET && ctx.host_ok(coding);
            return same.then_some(false);
        }
        let pool = ctx.pool(target)?;
        let is_free = ctx.state(shown) == WorkerState::Ready
            && ctx.usable_members(&pool, coding).contains(&shown);
        let shares = matches!(pool.lb, TeamRouting::LeastBusy | TeamRouting::RoundRobin);
        is_free.then_some(shares && pool.workers.len() > 1)
    };
    // The bot comes from the first target that has it, whatever the targets after it say.
    let chain = ctx.chain(ctx.rule(unit));
    let kept = chain.into_iter().find_map(takes_turns) == Some(false);
    kept.then(|| RoutePick {
        target: if is_host {
            RouteTarget::Host
        } else {
            RouteTarget::Worker(shown.to_string())
        },
        coding: coding && !is_host,
        reason: reason.clone(),
    })
}

/// `first_member` lets a rule hand the unit to its group although no word and no JEV answer
/// speaks for a member.
fn choose_from<'a>(
    ctx: &RouteCtx<'a>,
    unit: &Unit,
    rule: Option<&'a RouteRule>,
    first_member: bool,
) -> RoutePick {
    let coding = ctx.runs_as_coding(unit);
    let mut draft = Draft::new(ctx, unit, coding);
    if let Some(slug) = unit.mention.as_deref() {
        return draft.mentioned(slug);
    }
    draft.why.rule = rule.map(|r| r.name.clone());

    let chain = ctx.chain(rule);
    let mut somebody_up = false;
    for target in &chain {
        let (pool, members) = match ctx.stop(target, coding) {
            None => continue,
            Some(Stop::Host) => return draft.host(somebody_up, chain[0] == HOST_TARGET),
            Some(Stop::Pool { pool, members }) => (pool, members),
        };
        somebody_up = true;
        let named_group = target != &TEAM_POOL && !target.starts_with('@');
        draft.why.pool = named_group.then(|| pool.name.clone());
        let suggested = unit
            .suggested
            .as_deref()
            .and_then(|s| members.iter().copied().find(|m| *m == s));
        match (pool.lb, suggested) {
            (TeamRouting::LeastBusy, _) if rule.is_some() => {
                return draft.worker(members[0], "rule", 1.0)
            }
            (TeamRouting::LeastBusy, _) => return draft.worker(members[0], "least_busy", 1.0),
            (TeamRouting::RoundRobin, _) => {
                let idle_longest = members.iter().copied().min_by_key(|slug| {
                    let (active, _, last_used) = ctx.order(slug);
                    (last_used, active, *slug)
                });
                return draft.worker(idle_longest.unwrap_or(members[0]), "round_robin", 1.0);
            }
            (TeamRouting::HostPick, Some(slug)) => return draft.worker(slug, "host_pick", 1.0),
            (TeamRouting::HostPick | TeamRouting::Auto, _) => {}
        }
        let vote = Vote {
            ctx,
            members: &members,
            suggested,
            host_may_answer: rule.is_none() && ctx.cfg.fallback_to_host && ctx.host_ok(coding),
        };
        let baseline = vote.best(None);
        draft.why.baseline = Some(baseline.unwrap_or(HOST_TARGET).to_string());
        let (chosen, confidence, evidence) = vote.with_jev(baseline);
        draft.why.jev = evidence;
        match chosen {
            Some(slug) if chosen != baseline => return draft.worker(slug, "jev", confidence),
            Some(slug) => {
                let hit = ctx.scored(slug).is_some_and(|s| !s.skill_hits.is_empty());
                let source = if ctx.fit(slug) < GATE || (suggested == Some(slug) && !hit) {
                    "plan"
                } else if hit {
                    "skills"
                } else {
                    "profile"
                };
                return draft.worker(slug, source, confidence);
            }
            None if baseline.is_some() => return draft.host(true, false),
            None if rule.is_some() && first_member => return draft.worker(members[0], "rule", 1.0),
            None => {}
        }
    }
    draft.last_resort(&chain, somebody_up)
}

/// The choice inside one group that shares by score.
struct Vote<'c, 'a> {
    ctx: &'c RouteCtx<'a>,
    members: &'c [&'a str],
    suggested: Option<&'a str>,
    /// Without a rule the host is the alternative to every member.
    host_may_answer: bool,
}

impl<'a> Vote<'_, 'a> {
    fn value(&self, slug: &str) -> f64 {
        let fit = self.ctx.fit(slug);
        if self.suggested == Some(slug) {
            fit.max(SUGGESTED_FIT) + NEAR_TIE
        } else {
            fit
        }
    }

    fn value_with(&self, slug: &str, jev: Option<&JevUnit>) -> f64 {
        self.value(slug) + jev.map_or(0.0, |j| JEV_WEIGHT * j.p_of_bot(slug))
    }

    /// The first member that is nearly as good as the best one, if that one is good enough.
    /// Load only decides between equals: these bots are specialists, not copies.
    fn best(&self, jev: Option<&JevUnit>) -> Option<&'a str> {
        let value = |slug: &str| self.value_with(slug, jev);
        let bar = match jev {
            Some(j) if self.host_may_answer => GATE + JEV_NONE_WEIGHT * j.p(JEV_NONE),
            _ => GATE,
        };
        let best = self.members.iter().map(|s| value(s)).fold(0.0, f64::max);
        // A hair less than the band, so that a suggestion (0.60) beats a plain match (0.50).
        let is_equal = |slug: &str| best - value(slug) < NEAR_TIE - 1e-9;
        if best < bar {
            return None;
        }
        let first = self.members.iter().copied().find(|s| is_equal(s))?;
        // Who worked last changes while a plan is carried out; the suggestion does not.
        let rank = |slug: &str| (self.ctx.order(slug).0, self.ctx.order(slug).1);
        let suggested = self.suggested.filter(|s| is_equal(s));
        Some(
            suggested
                .filter(|s| rank(s) == rank(first))
                .unwrap_or(first),
        )
    }

    /// The pick after JEV, its confidence and the evidence.
    fn with_jev(
        &self,
        baseline: Option<&'a str>,
    ) -> (Option<&'a str>, f64, Option<JevRouteEvidence>) {
        let sure = |slug: Option<&str>, jev| slug.map_or(0.0, |s| self.value_with(s, jev).min(1.0));
        let Some(jev) = self.ctx.jev else {
            return (baseline, sure(baseline, None), None);
        };
        let min_p = f64::from(self.ctx.cfg.min_confidence_pct) / 100.0;
        let is_open = |slug: &str| self.members.contains(&slug);
        let Some(view) = weigh_jev(jev, self.ctx.mode, min_p, is_open) else {
            let evidence = JevRouteEvidence {
                note: "unavailable".to_string(),
                latency_ms: jev.latency_ms,
                tier: jev.tier.clone(),
                ..JevRouteEvidence::default()
            };
            return (baseline, sure(baseline, None), Some(evidence));
        };
        let nobody = view.top == JEV_NONE;
        let named = self.members.iter().copied();
        let named = named.filter(|_| !nobody).find(|m| *m == view.top);
        let (chosen, confidence) = match view.weight {
            JevWeight::Nothing => (baseline, sure(baseline, None)),
            JevWeight::Points => {
                let chosen = self.best(Some(jev));
                // The confidence of an unchanged pick is that of the words.
                let by = (chosen != baseline).then_some(jev);
                (chosen, sure(chosen, by))
            }
            JevWeight::Verdict if nobody && self.host_may_answer => (None, view.p),
            JevWeight::Verdict => match named {
                Some(slug) if named != baseline => (Some(slug), view.p),
                _ => (baseline, sure(baseline, None)),
            },
        };
        let note = if self.ctx.mode == JevRuntimeMode::Shadow {
            "watched"
        } else if !nobody && named.is_none() {
            "not_available"
        } else if view.weight == JevWeight::Nothing {
            "unsure"
        } else if chosen != baseline {
            "changed_pick"
        } else if chosen == named {
            "agreed"
        } else {
            "outvoted"
        };
        let evidence = JevRouteEvidence {
            note: note.to_string(),
            pick: Some(view.top.to_string()),
            p: view.p,
            margin: view.margin,
            latency_ms: jev.latency_ms,
            tier: jev.tier.clone(),
            who: jev.who.clone(),
        };
        (chosen, confidence, Some(evidence))
    }
}

/// A pick in the making.
struct Draft<'c, 'a> {
    ctx: &'c RouteCtx<'a>,
    coding: bool,
    why: RouteReason,
}

impl<'c, 'a> Draft<'c, 'a> {
    fn new(ctx: &'c RouteCtx<'a>, unit: &Unit, coding: bool) -> Self {
        let mut why = RouteReason {
            candidates: ctx.candidates(coding),
            ..RouteReason::default()
        };
        if !ctx.tried.is_empty() {
            why.flags.push(FLAG_REROUTED.to_string());
        }
        if unit.wants_coding == Some(true) && !coding {
            why.flags.push(FLAG_CODING_AS_TEXT.to_string());
        }
        let stranger = |s: &String| ctx.cfg.worker(s).is_none();
        if unit.suggested.as_ref().is_some_and(stranger) {
            why.flags.push(FLAG_UNKNOWN_SUGGESTION.to_string());
        }
        Self { ctx, coding, why }
    }

    fn flag(&mut self, flag: &str) {
        if !self.why.flags.iter().any(|f| f == flag) {
            self.why.flags.push(flag.to_string());
        }
    }

    /// The owner's word ends a rest, but it does not wake a bot that cannot work.
    fn mentioned(mut self, slug: &str) -> RoutePick {
        if self.ctx.is_usable(slug) {
            if self.coding && !self.ctx.may_code(slug) {
                self.flag(FLAG_CODING_AS_TEXT);
                self.coding = false;
            }
            self.why.baseline = Some(slug.to_string());
            return self.worker(slug, "mention", 1.0);
        }
        self.named_are_out(&[slug])
    }

    /// None of the bots the owner named can work.
    fn named_are_out(mut self, slugs: &[&str]) -> RoutePick {
        self.flag(FLAG_REROUTED);
        let reason = |slug: &&str| format!("@{slug}: {}", self.ctx.candidate_reason(slug, false));
        let why = slugs.iter().map(reason).collect::<Vec<_>>().join(", ");
        if self.ctx.cfg.fallback_to_host && self.ctx.host_ok(self.coding) {
            let host = self.ctx.host_name();
            return self.host_because(format!("{why}, so @{host} answers"));
        }
        let mut pick = self.nobody();
        pick.reason.detail = why;
        pick
    }

    fn worker(mut self, slug: &str, source: &str, confidence: f64) -> RoutePick {
        // The pick leads the list, whatever the scores say.
        if let Some(at) = self.why.candidates.iter().position(|c| c.slug == slug) {
            let pick = self.why.candidates.remove(at);
            self.why.candidates.insert(0, pick);
        }
        self.why.baseline.get_or_insert_with(|| slug.to_string());
        self.why.source = source.to_string();
        self.why.confidence = confidence;
        self.why.detail = self.explain(slug);
        RoutePick {
            target: RouteTarget::Worker(slug.to_string()),
            coding: self.coding,
            reason: self.why,
        }
    }

    fn explain(&self, slug: &str) -> String {
        let hits = |list: &[String]| {
            let shown: Vec<String> = list.iter().take(5).map(|w| format!("'{w}'")).collect();
            shown.join(", ")
        };
        let scored = self.ctx.scored(slug);
        let skills = scored.map_or(String::new(), |s| hits(&s.skill_hits));
        let rule = self.why.rule.as_deref();
        match self.why.source.as_str() {
            "mention" => format!("@{slug}: named in the request"),
            "rule" => format!("@{slug}: rule '{}'", rule.unwrap_or_default()),
            "skills" => format!("@{slug} matches {skills}"),
            "profile" => {
                let words = scored.map_or(String::new(), |s| hits(&s.text_hits));
                format!("@{slug}: its description matches {words}")
            }
            "plan" => format!("@{slug}: suggested by the plan"),
            "host_pick" => format!("@{slug}: picked in the plan"),
            "least_busy" => format!("@{slug}: the least busy"),
            "round_robin" => format!("@{slug}: next in turn"),
            "least_bad" => format!("@{slug}: nobody is ready, and its rest ends first"),
            "jev" => {
                let sure = self.why.jev.as_ref().and_then(|j| j.who.get(slug));
                let pct = sure.copied().unwrap_or(0.0) * 100.0;
                if skills.is_empty() {
                    format!("@{slug}: JEV {pct:.0}% sure, no skill word matched")
                } else {
                    format!("@{slug}: JEV {pct:.0}% sure, and it matches {skills}")
                }
            }
            _ => format!("@{slug}"),
        }
    }

    /// `first`: a rule sends the unit to the host before anybody else.
    fn host(self, somebody_up: bool, first: bool) -> RoutePick {
        let host = self.ctx.host_name();
        let by_jev = self.why.jev.as_ref().filter(|j| j.note == "changed_pick");
        let detail = if let Some(jev) = by_jev {
            let pct = jev.who.get(JEV_NONE).copied().unwrap_or(0.0) * 100.0;
            format!("JEV {pct:.0}% sure that no worker fits, so @{host} answers")
        } else if let Some(rule) = self.why.rule.as_ref().filter(|_| first) {
            format!("rule '{rule}' sends this to @{host}")
        } else if let Some(out) = self.best_is_out() {
            format!("{out}, so @{host} answers")
        } else if somebody_up {
            format!("no worker matches, so @{host} answers")
        } else {
            format!("no worker is ready, so @{host} answers")
        };
        self.host_because(detail)
    }

    /// The words of one bot fit best, but it cannot take the unit now. Under a rule only the
    /// bots of the rule count, and it is the rule that says why.
    fn best_is_out(&self) -> Option<String> {
        let all = self.why.candidates.iter();
        let best = all.reduce(|top, c| if c.score > top.score { c } else { top })?;
        let is_out = best.score >= GATE && !best.eligible && !self.ctx.is_tried(&best.slug);
        (is_out && self.why.rule.is_none()).then(|| {
            let (slug, reason) = (&best.slug, &best.reason);
            format!("the best match @{slug} cannot take it now ({reason})")
        })
    }

    fn host_because(mut self, detail: String) -> RoutePick {
        self.why.source = "fallback_host".to_string();
        self.why.confidence = 0.0;
        self.why.pool = None;
        self.why
            .baseline
            .get_or_insert_with(|| HOST_TARGET.to_string());
        self.why.detail = detail;
        RoutePick {
            target: RouteTarget::Host,
            coding: false,
            reason: self.why,
        }
    }

    /// No target took the unit and the host may not step in: wake whoever is due first, but
    /// never for work that changes files.
    fn last_resort(mut self, chain: &[&str], somebody_up: bool) -> RoutePick {
        if self.coding {
            return self.nobody();
        }
        let mut idle: Vec<&str> = chain
            .iter()
            .filter(|t| **t != HOST_TARGET)
            .filter_map(|t| self.ctx.pool(t))
            .flat_map(|pool| self.ctx.usable_members(&pool, false))
            .filter(|slug| !self.ctx.is_up(slug))
            // While others are up, only a bot that would have been the right one counts.
            .filter(|slug| !somebody_up || self.ctx.fit(slug) >= GATE)
            .collect();
        idle.sort_by_key(|slug| {
            let until = self.ctx.now.get(*slug).and_then(|w| w.health.until);
            (until.unwrap_or(0), *slug)
        });
        match idle.first() {
            Some(slug) => {
                self.flag(FLAG_PANIC);
                self.why.pool = None;
                self.worker(slug, "least_bad", 0.0)
            }
            None => self.nobody(),
        }
    }

    fn nobody(mut self) -> RoutePick {
        self.flag(FLAG_NOBODY);
        self.why.source = "skills".to_string();
        self.why.confidence = 0.0;
        self.why.pool = None;
        self.why.detail = if self.coding {
            "no worker may take this coding item right now".to_string()
        } else {
            let out = self.best_is_out();
            out.unwrap_or_else(|| "no worker matches".to_string())
        };
        RoutePick {
            target: RouteTarget::Nobody,
            coding: self.coding,
            reason: self.why,
        }
    }
}

/// What the gate knows before JEV is asked.
#[derive(Debug, Clone, PartialEq)]
pub struct GatePlan {
    pub unit: Unit,
    pub scores: Vec<Scored>,
    shape: RequestShape,
    source: &'static str,
    /// Several bots the owner named, when none of them can work.
    out: Vec<String>,
    /// Bots to offer JEV; empty = do not ask.
    pub ask: Vec<String>,
    /// Also ask JEV whether the request holds several jobs.
    pub ask_parts: bool,
}

impl GatePlan {
    /// The word rules want a plan from the host.
    pub fn wants_plan(&self) -> bool {
        self.shape == RequestShape::Team
    }
}

/// First half of the gate: mentions, small talk, lists, several jobs, rules and words.
/// `mentions` are the members of the team the owner named, in order, whether they can work or
/// not. `ctx.scores` and `ctx.jev` are not used.
pub fn plan_gate(ctx: &RouteCtx<'_>, cards: &[Card], text: &str, mentions: &[String]) -> GatePlan {
    let text = text.trim();
    let mut plan = GatePlan {
        unit: Unit {
            text: text.to_string(),
            ..Unit::default()
        },
        scores: score(cards, text, &[]),
        shape: RequestShape::Direct,
        source: "nobody_matches",
        out: Vec::new(),
        ask: Vec::new(),
        ask_parts: false,
    };
    let settle = |plan: &mut GatePlan, shape, source| (plan.shape, plan.source) = (shape, source);
    match mentions {
        [] => {}
        [one] => {
            plan.unit.mention = Some(one.clone());
            settle(&mut plan, RequestShape::Single, "mention");
            return plan;
        }
        several if several.iter().any(|slug| ctx.is_usable(slug)) => {
            settle(&mut plan, RequestShape::Team, "mention");
            return plan;
        }
        several => {
            plan.out = several.to_vec();
            settle(&mut plan, RequestShape::Direct, "mention");
            return plan;
        }
    }
    if is_small_talk(text) {
        settle(&mut plan, RequestShape::Direct, "small_talk");
        return plan;
    }
    if !ctx.cfg.workers.iter().any(|w| ctx.is_usable(&w.slug)) {
        return plan;
    }
    if list_items(text).len() >= 2 {
        settle(&mut plan, RequestShape::Team, "list");
        return plan;
    }
    let parts = bots_by_part(cards, text);
    let rule = ctx.rule(&plan.unit);
    if parts.len() >= 2 && parts.iter().any(|slug| ctx.is_usable(slug)) {
        settle(&mut plan, RequestShape::Team, "several_jobs");
        plan.ask_parts = true;
    } else if rule.is_some_and(|r| !r.when.is_catch_all()) {
        settle(&mut plan, RequestShape::Single, "rule");
    } else if plan
        .scores
        .iter()
        .any(|s| s.fit >= GATE && ctx.is_usable(&s.slug))
    {
        settle(&mut plan, RequestShape::Single, "one_job");
    }
    plan.ask = jev_options(ctx, &plan.unit);
    // A question about the parts alone is not worth a call.
    plan.ask_parts &= !plan.ask.is_empty();
    plan
}

/// Second half of the gate. `ctx.jev` and `parts` are JEV's answer, if it was asked and its
/// mode lets it count.
pub fn finish_gate(ctx: &RouteCtx<'_>, plan: &GatePlan, parts: Option<f64>) -> GateDecision {
    let ctx = RouteCtx {
        scores: &plan.scores,
        ..*ctx
    };
    let mut decision = GateDecision {
        shape: plan.shape,
        source: plan.source.to_string(),
        parts,
        route: None,
    };
    let dropped = plan.shape == RequestShape::Team && !keep_plan(plan.source, parts, ctx.mode);
    if plan.source == "small_talk" || (plan.shape == RequestShape::Team && !dropped) {
        return decision;
    }
    // The default rule picks the group once there is work. By itself it makes none.
    let is_work = plan.source != "nobody_matches";
    let pick = if plan.out.is_empty() {
        choose_from(&ctx, &plan.unit, ctx.rule(&plan.unit), is_work)
    } else {
        let out: Vec<&str> = plan.out.iter().map(String::as_str).collect();
        Draft::new(&ctx, &plan.unit, false).named_are_out(&out)
    };
    let by_jev = dropped || jev_changed(&pick.reason);
    if by_jev {
        decision.source = "jev".to_string();
    }
    let RouteTarget::Worker(slug) = &pick.target else {
        decision.shape = RequestShape::Direct;
        decision.route = Some(answered_by_host(&ctx, pick));
        return decision;
    };
    if plan.source == "nobody_matches" && !by_jev {
        // A group that shares by turns names somebody for any small talk.
        return decision;
    }
    decision.shape = RequestShape::Single;
    // Only a plan can say whether files must change; a single item always runs as chat.
    if ctx.may_code(slug) && ctx.cfg.planner == TeamPlanner::Llm {
        decision.shape = RequestShape::Team;
        decision.source = "may_change_files".to_string();
    }
    decision.route = Some(pick.reason);
    decision
}

/// The owner is talking to the host, so it answers even where it may not step in for others.
fn answered_by_host(ctx: &RouteCtx<'_>, pick: RoutePick) -> RouteReason {
    let mut reason = pick.reason;
    if pick.target == RouteTarget::Nobody {
        reason.source = "fallback_host".to_string();
        reason.flags.retain(|f| f != FLAG_NOBODY);
        reason.detail += &format!(", so @{} answers", ctx.host_name());
    }
    reason
}

/// JEV made a difference to this pick.
pub fn jev_changed(reason: &RouteReason) -> bool {
    reason
        .jev
        .as_ref()
        .is_some_and(|j| j.note == "changed_pick")
}

/// JEV may drop a plan the word rules asked for. It never drops one the owner spelled out as
/// a list or by naming bots, and it never adds one.
fn keep_plan(found_by: &str, parts: Option<f64>, mode: JevRuntimeMode) -> bool {
    let active = matches!(mode, JevRuntimeMode::Advisory | JevRuntimeMode::Enforce);
    !(active && found_by == "several_jobs" && parts.is_some_and(|p| p <= JEV_ONE_JOB))
}

/// Whether an item gets another automatic attempt. `attempts` and `run_attempts` count those
/// made so far for the item and for the whole run; `started_coding` means files may already
/// have changed.
pub fn may_retry(
    outcome: AttemptOutcome,
    started_coding: bool,
    attempts: u32,
    max_retries: u8,
    run_attempts: u32,
    run_items: u32,
) -> bool {
    let retries = u32::from(max_retries);
    matches!(
        outcome,
        AttemptOutcome::BadResult | AttemptOutcome::Unavailable
    ) && !started_coding
        && attempts <= retries
        && run_attempts < run_items + run_items.div_ceil(2).max(retries)
}

/// The settings of a run combined with those of today, always the stricter of the two. A
/// worker that left the team is switched off.
pub fn stricter_config(run: &TeamConfigFile, today: &TeamConfigFile) -> TeamConfigFile {
    let mut out = run.clone();
    out.enabled &= today.enabled;
    out.fallback_to_host &= today.fallback_to_host;
    out.max_items = out.max_items.min(today.max_items);
    out.max_parallel = out.max_parallel.min(today.max_parallel);
    out.max_retries = out.max_retries.min(today.max_retries);
    out.item_timeout_secs = out.item_timeout_secs.min(today.item_timeout_secs);
    let influence = |mode| match mode {
        JevRuntimeMode::Off => 0,
        JevRuntimeMode::Shadow => 1,
        JevRuntimeMode::Advisory => 2,
        JevRuntimeMode::Enforce => 3,
    };
    let jev_today = today.effective_jev_mode();
    if influence(jev_today) < influence(run.effective_jev_mode()) {
        out.use_jev = jev_today != JevRuntimeMode::Off;
        out.jev_mode = jev_today;
    }
    if today.approval == TeamApproval::EveryItem {
        out.approval = TeamApproval::EveryItem;
    }
    for worker in &mut out.workers {
        match today.worker(&worker.slug) {
            Some(now) => {
                worker.enabled &= now.enabled;
                worker.allow_coding &= now.allow_coding;
                worker.max_parallel = worker.max_parallel.min(now.max_parallel);
            }
            None => {
                worker.enabled = false;
                worker.allow_coding = false;
            }
        }
    }
    for pool in &mut out.pools {
        if let Some(now) = today.pools.iter().find(|p| p.name == pool.name) {
            pool.max_parallel = pool.max_parallel.min(now.max_parallel);
        }
    }
    out
}

#[cfg(test)]
mod tests;
