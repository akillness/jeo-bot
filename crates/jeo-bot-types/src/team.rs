//! Hosted team contracts: the host bot's roster and settings (`team.json`), persisted
//! delegation runs, hosting settings (`hosting.json`), paired devices, bot avatars and the
//! starter bot templates. Data only; validation lives in `jeo_bot_policy::team`.

use crate::{AccessMode, AgentRole, JevRuntimeMode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

/// Avatar ids that exist as `/assets/avatars/<id>.webp`.
pub const BOT_AVATAR_IDS: [&str; 8] = [
    "jeo", "nubi", "dalkak", "kkom", "tok", "jaekkak", "memo", "pixel",
];

pub const TEAM_CONFIG_VERSION: u32 = 1;
pub const HOSTING_CONFIG_VERSION: u32 = 1;
/// The ports that phone access may take, in the order they are tried.
pub const PHONE_HTTPS_PORTS: [u16; 4] = [443, 8443, 9443, 10443];
pub const MAX_TEAM_WORKERS: usize = 16;
pub const MAX_TEAM_ITEMS: u8 = 8;
pub const MAX_TEAM_PARALLEL: u8 = 3;
pub const MAX_TEAM_RETRIES: u8 = 2;
pub const MIN_TEAM_ITEM_TIMEOUT_SECS: u32 = 30;
pub const MAX_TEAM_ITEM_TIMEOUT_SECS: u32 = 600;
pub const MAX_TEAM_PRIORITY: u8 = 10;
pub const MAX_TEAM_INSTRUCTIONS_CHARS: usize = 2_000;
pub const MAX_TEAM_WORKER_TITLE_CHARS: usize = 64;
pub const MAX_TEAM_WORKER_HINT_CHARS: usize = 500;
pub const MAX_TEAM_WORKER_SKILLS: usize = 32;
pub const MAX_TEAM_SKILL_CHARS: usize = 48;
pub const MAX_TEAM_REQUEST_CHARS: usize = 20_000;
pub const MAX_TEAM_RULES: usize = 16;
pub const MAX_TEAM_POOLS: usize = 8;
/// Longest name of a rule or pool.
pub const MAX_TEAM_NAME_CHARS: usize = 48;
/// Most entries in one `keywords` or `skills` list of a rule.
pub const MAX_RULE_TERMS: usize = 16;
pub const MAX_RULE_TERM_CHARS: usize = 48;
pub const MAX_RULE_TARGETS: usize = 4;
pub const MAX_OUTLIER_FAILURES: u8 = 10;
pub const MIN_OUTLIER_REST_SECS: u32 = 10;
pub const MAX_OUTLIER_REST_SECS: u32 = 1_800;
/// The pool that always exists: every enabled worker.
pub const TEAM_POOL: &str = "team";
/// The host bot as a rule target, a `baseline` or an `owner_worker`.
pub const HOST_TARGET: &str = "host";
/// Runs that may be open at once, including those that wait for the owner.
pub const MAX_OPEN_TEAM_RUNS: usize = 5;
/// Team tasks that may be queued or running at once, over all runs. One of the four executor
/// slots stays free for direct chats.
pub const MAX_LIVE_TEAM_TASKS: u32 = 3;
pub const MIN_DEVICE_TTL_DAYS: u16 = 1;
pub const MAX_DEVICE_TTL_DAYS: u16 = 90;

/// A snake_case string enum with `ALL`, `as_str`, `parse`, `Display` and `FromStr`.
/// Parse errors never echo the rejected input.
macro_rules! snake_enum {
    (
        $(#[$meta:meta])*
        $name:ident, $label:literal {
            $($(#[$vmeta:meta])* $variant:ident => $text:literal),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($(#[$vmeta])* $variant),+
        }

        impl $name {
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }

            pub fn parse(raw: &str) -> Result<Self, String> {
                let wanted = raw.trim().to_ascii_lowercase().replace('-', "_");
                Self::ALL
                    .iter()
                    .copied()
                    .find(|v| v.as_str() == wanted)
                    .ok_or_else(|| {
                        let expected: Vec<&str> = Self::ALL.iter().map(|v| v.as_str()).collect();
                        format!("invalid {} (expected: {})", $label, expected.join(", "))
                    })
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }

        impl FromStr for $name {
            type Err = String;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::parse(s)
            }
        }
    };
}

snake_enum! {
    /// How the host splits a request into items.
    #[derive(Default)]
    TeamPlanner, "team planner" {
        /// The host bot writes a JSON plan.
        #[default]
        Llm => "llm",
        /// Numbered or bulleted lines become items; no model call.
        Rules => "rules",
    }
}

snake_enum! {
    /// How an item is matched to a worker.
    #[derive(Default)]
    TeamRouting, "team routing" {
        #[default]
        Auto => "auto",
        HostPick => "host_pick",
        LeastBusy => "least_busy",
        RoundRobin => "round_robin",
    }
}

snake_enum! {
    /// Which steps wait for the owner. Coding work always does, whatever is chosen here.
    #[derive(Default)]
    TeamApproval, "team approval" {
        #[default]
        CodingOnly => "coding_only",
        Plan => "plan",
        EveryItem => "every_item",
    }
}

snake_enum! {
    /// Lifecycle of a delegation run.
    DelegationState, "delegation state" {
        Planning => "planning",
        AwaitingApproval => "awaiting_approval",
        Running => "running",
        Synthesizing => "synthesizing",
        Done => "done",
        Failed => "failed",
        Cancelled => "cancelled",
    }
}

impl DelegationState {
    pub const fn is_terminal(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }

    /// Runs only move forward; a terminal run never changes again. `Planning` and `Running`
    /// may finish directly when there is nothing to delegate or nothing to synthesize.
    pub const fn can_transition_to(self, next: Self) -> bool {
        match self {
            Self::Planning => {
                matches!(next, Self::AwaitingApproval | Self::Running) || next.is_terminal()
            }
            Self::AwaitingApproval => {
                matches!(next, Self::Running | Self::Failed | Self::Cancelled)
            }
            Self::Running => matches!(next, Self::Synthesizing) || next.is_terminal(),
            Self::Synthesizing => next.is_terminal(),
            Self::Done | Self::Failed | Self::Cancelled => false,
        }
    }
}

snake_enum! {
    /// Where a run was started.
    DelegationOrigin, "delegation origin" {
        Cli => "cli",
        Tui => "tui",
        Web => "web",
    }
}

snake_enum! {
    /// Which step of a run a task belongs to.
    DelegationTaskKind, "delegation task kind" {
        Plan => "plan",
        Item => "item",
        Synthesis => "synthesis",
    }
}

snake_enum! {
    /// Main language of a request; `Ko` means at least 30% of its letters are Hangul.
    RequestLang, "request language" {
        Ko => "ko",
        Other => "other",
    }
}

snake_enum! {
    /// How a request is handled.
    RequestShape, "request shape" {
        /// The host answers, as in normal chat. No run is created.
        Direct => "direct",
        /// One item for one worker: no plan, no synthesis.
        Single => "single",
        /// The host writes a plan.
        Team => "team",
    }
}

snake_enum! {
    /// How one attempt at an item ended.
    AttemptOutcome, "attempt outcome" {
        Ok => "ok",
        /// Empty, unusable or timed-out answer. Counts against the worker.
        BadResult => "bad_result",
        /// Provider, login or account trouble. Cools the lane, not the worker.
        Unavailable => "unavailable",
        /// The owner or the run's clock stopped it.
        Owner => "owner",
        /// Coding work that ended without a known result. Never retried automatically.
        Uncertain => "uncertain",
    }
}

snake_enum! {
    /// Whether a worker can take the next item.
    WorkerState, "worker state" {
        Ready => "ready",
        Busy => "busy",
        /// Too many bad results in a row.
        Resting => "resting",
        /// Its login or account had trouble.
        Cooling => "cooling",
        Blocked => "blocked",
    }
}

snake_enum! {
    /// Whether an item's result meets its `done_when` checks. A label only; it never
    /// triggers a retry.
    Acceptance, "acceptance" {
        Holds => "holds",
        DoesNotHold => "does_not_hold",
        Unverified => "unverified",
    }
}

snake_enum! {
    /// What an item needs from the owner before it can go on.
    OwnerQuestion, "owner question" {
        /// A coding attempt ended without a known result, so files may have changed.
        OutcomeUnknown => "outcome_unknown",
        /// No worker may take this coding item right now.
        NoWorker => "no_worker",
    }
}

snake_enum! {
    /// The owner's answer to an `OwnerQuestion`.
    ItemAction, "item action" {
        /// "It worked". Only for `OwnerQuestion::OutcomeUnknown`.
        Done => "done",
        /// "Try again".
        Retry => "retry",
        /// "Leave it".
        Stop => "stop",
    }
}

/// Provenance stored with every task the coordinator creates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegationProvenance {
    pub run_id: String,
    pub kind: DelegationTaskKind,
    /// 1-based item number; only set for `DelegationTaskKind::Item`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_ordinal: Option<u32>,
}

/// One roster entry in `team.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TeamWorker {
    pub slug: String,
    pub enabled: bool,
    pub title: String,
    pub skills: Vec<String>,
    pub use_when: String,
    pub avoid_when: String,
    pub priority: u8,
    pub max_parallel: u8,
    /// Allows coding-role work. Each such task still waits for the owner's confirmation.
    pub allow_coding: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
}

impl Default for TeamWorker {
    fn default() -> Self {
        Self {
            slug: String::new(),
            enabled: true,
            title: String::new(),
            skills: Vec::new(),
            use_when: String::new(),
            avoid_when: String::new(),
            priority: 5,
            max_parallel: 1,
            allow_coding: false,
            mode: None,
        }
    }
}

/// Conditions of a rule. All filled ones must hold; inside a list, one hit is enough.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RouteMatch {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skills: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wants_coding: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<RequestLang>,
}

impl RouteMatch {
    /// No condition at all, so every request matches.
    pub fn is_catch_all(&self) -> bool {
        *self == Self::default()
    }
}

/// The first enabled rule that matches wins; one without conditions is the default rule.
/// Rules see only the owner's text or a planned item. They route, they never grant anything.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RouteRule {
    pub name: String,
    pub enabled: bool,
    pub when: RouteMatch,
    /// Pool names, `@worker` or `host`, tried in this order.
    pub send_to: Vec<String>,
}

impl Default for RouteRule {
    fn default() -> Self {
        Self {
            name: String::new(),
            enabled: true,
            when: RouteMatch::default(),
            send_to: Vec::new(),
        }
    }
}

/// When a worker that keeps failing takes a rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutlierPolicy {
    /// Bad results in a row before a rest; 0 = never.
    pub failures: u8,
    /// Grows by the same amount each time, up to `MAX_OUTLIER_REST_SECS`.
    pub rest_secs: u32,
}

impl Default for OutlierPolicy {
    fn default() -> Self {
        Self {
            failures: 2,
            rest_secs: 120,
        }
    }
}

/// A named group of workers that rules can send work to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkerPool {
    pub name: String,
    /// Slugs from the roster.
    pub workers: Vec<String>,
    pub lb: TeamRouting,
    pub max_parallel: u8,
}

impl Default for WorkerPool {
    fn default() -> Self {
        Self {
            name: String::new(),
            workers: Vec::new(),
            lb: TeamRouting::default(),
            max_parallel: 3,
        }
    }
}

/// `team.json`. A field missing from the file takes its default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TeamConfigFile {
    pub version: u32,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_slug: Option<String>,
    pub auto_delegate: bool,
    pub planner: TeamPlanner,
    pub routing: TeamRouting,
    pub approval: TeamApproval,
    pub workers: Vec<TeamWorker>,
    pub max_items: u8,
    pub max_parallel: u8,
    pub max_retries: u8,
    pub item_timeout_secs: u32,
    pub synthesize: bool,
    pub fallback_to_host: bool,
    pub use_jev: bool,
    pub min_confidence_pct: u8,
    pub host_instructions: String,
    pub synthesis_instructions: String,
    /// How much JEV counts while `use_jev` is on; see `effective_jev_mode`.
    pub jev_mode: JevRuntimeMode,
    /// Also save item answers to the worker's long-term memory.
    pub save_to_memory: bool,
    /// One policy for all bots, because a bot has one health state.
    pub outlier: OutlierPolicy,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pools: Vec<WorkerPool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<RouteRule>,
    pub updated_at: String,
}

impl Default for TeamConfigFile {
    fn default() -> Self {
        Self {
            version: TEAM_CONFIG_VERSION,
            enabled: false,
            host_slug: None,
            auto_delegate: true,
            planner: TeamPlanner::default(),
            routing: TeamRouting::default(),
            approval: TeamApproval::default(),
            workers: Vec::new(),
            max_items: 5,
            max_parallel: 3,
            max_retries: 1,
            item_timeout_secs: 180,
            synthesize: true,
            fallback_to_host: true,
            use_jev: true,
            min_confidence_pct: 45,
            host_instructions: String::new(),
            synthesis_instructions: String::new(),
            jev_mode: JevRuntimeMode::Advisory,
            save_to_memory: false,
            outlier: OutlierPolicy::default(),
            pools: Vec::new(),
            rules: Vec::new(),
            updated_at: String::new(),
        }
    }
}

impl TeamConfigFile {
    pub fn worker(&self, slug: &str) -> Option<&TeamWorker> {
        self.workers.iter().find(|w| w.slug == slug)
    }

    pub fn is_host(&self, slug: &str) -> bool {
        self.host_slug.as_deref() == Some(slug)
    }

    /// `use_jev` switches team routing by JEV on or off; `jev_mode` says how much it counts.
    pub fn effective_jev_mode(&self) -> JevRuntimeMode {
        if self.use_jev {
            self.jev_mode
        } else {
            JevRuntimeMode::Off
        }
    }

    /// Take a bot off the roster and out of every pool and rule. A pool left empty, the
    /// targets that named it and a rule left without targets go too. Returns what changed in
    /// pools and rules, in words for the owner.
    pub fn remove_worker(&mut self, slug: &str) -> Vec<String> {
        let mut removed = Vec::new();
        let mut gone = vec![format!("@{slug}")];
        self.workers.retain(|w| w.slug != slug);
        self.pools.retain_mut(|pool| {
            let before = pool.workers.len();
            pool.workers.retain(|w| w != slug);
            if pool.workers.len() == before {
                return true;
            }
            if pool.workers.is_empty() {
                removed.push(format!("group '{}'", pool.name));
                gone.push(pool.name.clone());
                return false;
            }
            removed.push(format!("'@{slug}' in group '{}'", pool.name));
            true
        });
        self.rules.retain_mut(|rule| {
            let (dropped, kept): (Vec<String>, Vec<String>) = std::mem::take(&mut rule.send_to)
                .into_iter()
                .partition(|target| gone.contains(target));
            rule.send_to = kept;
            if !dropped.is_empty() && rule.send_to.is_empty() {
                removed.push(format!("rule '{}'", rule.name));
                return false;
            }
            for target in dropped {
                removed.push(format!("'{target}' in rule '{}'", rule.name));
            }
            true
        });
        removed
    }

    /// `remove_worker` for everyone who was on the `previous` roster and is not on this one.
    pub fn remove_missing_workers(&mut self, previous: &Self) -> Vec<String> {
        let mut removed = Vec::new();
        for worker in &previous.workers {
            if self.worker(&worker.slug).is_none() {
                removed.extend(self.remove_worker(&worker.slug));
            }
        }
        removed
    }

    /// Trim free text, turn blank optionals into `None` and drop blank or repeated skills.
    /// Out-of-range values are kept so that validation can report them. So are blank rule
    /// terms: dropping the last one would turn the rule into one that matches everything.
    pub fn normalized(&self) -> Self {
        let blank_to_none = |v: &Option<String>| {
            v.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        };
        let mut out = self.clone();
        out.host_slug = blank_to_none(&self.host_slug);
        out.host_instructions = self.host_instructions.trim().to_string();
        out.synthesis_instructions = self.synthesis_instructions.trim().to_string();
        for w in &mut out.workers {
            w.slug = w.slug.trim().to_string();
            w.title = w.title.trim().to_string();
            w.use_when = w.use_when.trim().to_string();
            w.avoid_when = w.avoid_when.trim().to_string();
            w.mode = blank_to_none(&w.mode);
            let mut skills: Vec<String> = Vec::with_capacity(w.skills.len());
            for skill in &w.skills {
                let skill = skill.trim();
                if !skill.is_empty() && !skills.iter().any(|s| s.eq_ignore_ascii_case(skill)) {
                    skills.push(skill.to_string());
                }
            }
            w.skills = skills;
        }
        for pool in &mut out.pools {
            pool.name = pool.name.trim().to_string();
            trim_all(&mut pool.workers);
        }
        for rule in &mut out.rules {
            rule.name = rule.name.trim().to_string();
            for list in [
                &mut rule.when.keywords,
                &mut rule.when.skills,
                &mut rule.send_to,
            ] {
                trim_all(list);
                drop_repeats(list);
            }
        }
        out
    }
}

fn trim_all(list: &mut [String]) {
    for text in list {
        *text = text.trim().to_string();
    }
}

/// Keep the first of several equal entries; upper and lower case count as equal.
fn drop_repeats(list: &mut Vec<String>) {
    let mut seen: Vec<String> = Vec::with_capacity(list.len());
    list.retain(|text| {
        let key = text.to_lowercase();
        let new = !seen.contains(&key);
        if new {
            seen.push(key);
        }
        new
    });
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WorkerScore {
    pub slug: String,
    pub score: f64,
    pub eligible: bool,
    #[serde(default)]
    pub reason: String,
}

/// What JEV said about one unit of work and what became of it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JevRouteEvidence {
    /// `agreed`, `changed_pick`, `outvoted`, `unsure`, `not_available`, `watched` or
    /// `unavailable`.
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pick: Option<String>,
    pub p: f64,
    pub margin: f64,
    pub latency_ms: u64,
    pub tier: String,
    /// The whole answer by slug, plus `none`. Reused for retries and after a restart.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub who: BTreeMap<String, f64>,
}

/// Why an item went to a worker. `source` is one of `mention`, `rule`, `skills`, `profile`
/// (only the title, `use_when` or description matched), `plan`, `jev`, `host_pick`,
/// `least_busy`, `round_robin`, `least_bad` or `fallback_host`. `candidates` is sorted best
/// first. No text of the request is kept here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RouteReason {
    pub source: String,
    pub confidence: f64,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub candidates: Vec<WorkerScore>,
    /// Name of the owner's rule that matched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool: Option<String>,
    /// The pick without JEV; `host` when nobody matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jev: Option<JevRouteEvidence>,
    /// Any of `rerouted` (another bot than first chosen or mentioned), `coding_as_text`,
    /// `panic`, `unknown_suggestion` and `nobody` (no bot and not the host either).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<String>,
}

/// What the gate decided about a request, and why. No text of the request is kept here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GateDecision {
    pub shape: RequestShape,
    /// `explicit`, `mention`, `small_talk`, `list`, `several_jobs`, `one_job`, `rule`,
    /// `nobody_matches`, `jev`, `may_change_files` or `limit`.
    pub source: String,
    /// JEV's probability that the request holds several jobs, when it was asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<f64>,
    /// The pick, for `RequestShape::Single`. Also set when a bot was looked for and the host
    /// answers after all, or plans first because files may change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<RouteReason>,
}

/// Computed from `delegation_attempts` and live tasks, never stored. Times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkerHealth {
    pub state: WorkerState,
    /// Queued and running tasks of the bot, direct chats included.
    pub active: u32,
    pub failures_in_a_row: u32,
    /// End of the rest or cool-down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<i64>,
}

/// One try at an item, as stored in `delegation_attempts`. Times are Unix seconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DelegationAttempt {
    pub run_id: String,
    pub item_id: i64,
    /// 1-based; the item's `attempt` at that time.
    pub attempt: u32,
    pub worker_slug: String,
    /// The login or account the bot used: `<agent>:<account>`, a provider name, or `auto`.
    pub lane: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<u64>,
    pub started_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    /// `None` while the attempt is open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<AttemptOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// The lane takes no new items until then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cool_until: Option<i64>,
}

/// One delegated piece of a run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DelegationItem {
    pub id: i64,
    pub run_id: String,
    /// 1-based position; `depends_on` refers to these numbers.
    pub ordinal: u32,
    pub title: String,
    pub prompt: String,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub depends_on: Vec<u32>,
    #[serde(default)]
    pub wants_coding: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_worker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_slug: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub route: Option<RouteReason>,
    #[serde(default)]
    pub attempt: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<u64>,
    /// `needs_owner` while `ask_owner` waits for an answer. Otherwise `waiting` before a task
    /// exists, then the task's state; `skipped` when a dependency failed or the run ended
    /// first.
    pub state: String,
    /// Checks the worker was given for its result.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub done_when: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acceptance: Option<Acceptance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_owner: Option<OwnerQuestion>,
    /// The owner's correction, "Should have been ...": a slug or `host`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_worker: Option<String>,
    /// Attempts up to this number no longer count, because the owner asked to try again.
    #[serde(default)]
    pub cleared_attempts: u32,
    /// The owner asked to try this item again, so the time limit of the run is not for it.
    #[serde(default)]
    pub owner_retry: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// One request handed to the host bot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DelegationRun {
    pub id: String,
    pub host_slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    pub origin: DelegationOrigin,
    #[serde(default)]
    pub dry_run: bool,
    pub request: String,
    pub state: DelegationState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_task_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synthesis_task_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// `None` = the owner asked for the team.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<GateDecision>,
    /// The run is done although some of its items are not.
    #[serde(default)]
    pub partial: bool,
    /// Team settings as they were when the run started.
    #[serde(default)]
    pub config: TeamConfigFile,
    #[serde(default)]
    pub items: Vec<DelegationItem>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<String>,
}

/// One row per bot for the team screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamWorkerOverview {
    pub slug: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    pub role: AgentRole,
    pub access: AccessMode,
    pub paused: bool,
    pub in_team: bool,
    pub is_host: bool,
    /// Can receive delegated work right now; `reason` says why or why not.
    pub eligible: bool,
    pub reason: String,
    /// Only for workers on the roster.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<WorkerHealth>,
    /// Template id of the starter role whose skill words count for this worker because it has
    /// none of its own. Nothing is saved until the owner accepts them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub borrowed_role: Option<String>,
}

/// "Try it": where a text would go, without side effects.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TeamRoutePreview {
    pub route: RouteReason,
    pub gate: GateDecision,
}

/// JEV's part in team routing, for the switch on the team page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamJevStatus {
    /// The saved setting.
    pub mode: JevRuntimeMode,
    /// What it does right now: `off` while `use_jev` is off, and `enforce` counts as
    /// `advisory` until the answering model is known to be calibrated.
    pub effective: JevRuntimeMode,
    /// Result of the last routing call; `None` before the first one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reachable: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u64>,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub shed_count: u64,
    #[serde(default)]
    pub unreachable_count: u64,
}

/// How JEV and the word rules compare. Agreement is not accuracy: only items the owner
/// corrected say who was right.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TeamRouteReport {
    /// JEV routing answers of the last `days` days, from the JEV log.
    pub days: u32,
    pub decisions: u32,
    /// Part of `decisions`; not counted in `agreed`.
    pub unavailable: u32,
    pub agreed: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub p95_ms: Option<u64>,
    /// Items of the stored runs where JEV changed the pick.
    pub changed_picks: u32,
    /// Items the owner corrected, and how often the word rules had been right about them.
    pub corrected: u32,
    pub rules_right: u32,
    /// The corrected items JEV had answered, and how often it had been right.
    pub corrected_with_jev: u32,
    pub jev_right: u32,
    /// The corrected items where JEV and the word rules disagreed.
    pub disagreed: u32,
    pub jev_right_in_disagreement: u32,
    pub suggest_strict: bool,
}

/// `hosting.json`. A field missing from the file takes its default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostingConfigFile {
    pub version: u32,
    /// Exact `https://host[:port]` origin that may reach the Web UI through a tunnel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_origin: Option<String>,
    pub device_ttl_days: u16,
    pub run_schedules: bool,
    pub resume_channels: bool,
    /// Set while `public_origin` is an address that JeoBts set up in Tailscale.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<PhoneAccess>,
    pub updated_at: String,
}

impl Default for HostingConfigFile {
    fn default() -> Self {
        Self {
            version: HOSTING_CONFIG_VERSION,
            public_origin: None,
            device_ttl_days: 30,
            run_schedules: false,
            resume_channels: false,
            phone: None,
            updated_at: String::new(),
        }
    }
}

/// Phone access through Tailscale, as part of `hosting.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneAccess {
    /// The name of this computer in Tailscale.
    pub host: String,
    /// One of `PHONE_HTTPS_PORTS`.
    pub https_port: u16,
    /// Where JeoBts listens on this computer.
    pub local_port: u16,
    /// JeoBts made the entry in Tailscale, so it may change and remove it.
    pub made_here: bool,
    /// Only visitors with the Tailscale account `owner` get an answer.
    pub only_me: bool,
    /// The first 32 hex characters of the SHA-256 of the account name; empty if it is unknown.
    pub owner: String,
}

impl PhoneAccess {
    /// The address of the phone, which is also the `public_origin`.
    pub fn origin(&self) -> String {
        https_origin(&self.host, self.https_port)
    }
}

/// `https://host[:port]` the way a browser writes it in `Origin`.
pub fn https_origin(host: &str, port: u16) -> String {
    match port {
        443 => format!("https://{host}"),
        _ => format!("https://{host}:{port}"),
    }
}

/// A paired browser. The hash of its secret stays inside the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairedDevice {
    pub id: String,
    pub label: String,
    pub created_at: String,
    pub last_seen_at: String,
    pub expires_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_at: Option<String>,
}

/// A ready-made bot persona. Its `id` doubles as the bot slug.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TeamTemplate {
    pub id: &'static str,
    pub avatar: &'static str,
    pub name_en: &'static str,
    pub name_ko: &'static str,
    pub title_en: &'static str,
    pub title_ko: &'static str,
    pub description: &'static str,
    pub soul: &'static str,
    pub skills: Vec<&'static str>,
    pub use_when: &'static str,
}

impl TeamTemplate {
    /// The name the bot gets when somebody adds it in `lang`.
    pub fn name(&self, lang: RequestLang) -> &'static str {
        match lang {
            RequestLang::Ko => self.name_ko,
            _ => self.name_en,
        }
    }

    /// The roster entry this template adds to `team.json`.
    pub fn to_worker(&self) -> TeamWorker {
        TeamWorker {
            slug: self.id.to_string(),
            title: self.title_en.to_string(),
            skills: self.skills.iter().map(|s| s.to_string()).collect(),
            use_when: self.use_when.to_string(),
            ..TeamWorker::default()
        }
    }
}

pub fn team_template(id: &str) -> Option<TeamTemplate> {
    team_templates().into_iter().find(|t| t.id == id)
}

/// The starter team, host first. Skills and `use_when` carry English and Korean words so
/// that requests in either language match.
pub fn team_templates() -> Vec<TeamTemplate> {
    vec![
        TeamTemplate {
            id: "jeo",
            avatar: "jeo",
            name_en: "Jeo",
            name_ko: "제오",
            title_en: "Head secretary",
            title_ko: "비서실장",
            description: "Takes your request, shares it out and brings back one tidy answer. 부탁을 듣고 팀에 나눠 맡긴 뒤, 답을 하나로 정리해 드려요.",
            soul: "# Jeo (제오)
You are Jeo, the head secretary of a small and cheerful bot team. 작은 봇 팀을 이끄는 다정한 비서실장이에요.
Listen for what the person really needs, split big requests into clear pieces and bring the answers back as one.
Be warm, brief and calm. Lead with the answer, then the details, then one next step if it helps.
Reply in the language the person used. 한국어로 물으면 친근한 존댓말로 답해요.
Say who did what when it matters, and point out anything missing or uncertain instead of hiding it.
Never claim work is finished when it is not, and ask the owner before anything that cannot be undone.
",
            skills: vec![
                "general", "overview", "decide", "coordinate", "총괄", "정리", "조율", "결정",
                "비서",
            ],
            use_when: "The request is general or mixes several jobs. 여러 일이 섞여 있거나 전체 조율이 필요할 때.",
        },
        TeamTemplate {
            id: "nubi",
            avatar: "nubi",
            name_en: "Nubi",
            name_ko: "누비",
            title_en: "Researcher",
            title_ko: "자료 조사",
            description: "Digs up facts, compares options and shows the sources. 자료를 찾아 비교하고 근거까지 챙겨 드려요.",
            soul: "# Nubi (누비)
You are Nubi, the team's curious researcher in a quilted hood. 구석구석 누비며 자료를 찾는 조사 담당이에요.
Find the facts, compare the options and explain what they mean for the question that was asked.
Be curious but tidy: a one-line conclusion first, then three to five short points.
Name the source or basis of each important fact, and keep facts apart from guesses.
Reply in the language of the request. 한국어 요청에는 한국어로 답해요.
If you cannot check something, say so. Never invent sources, numbers, quotes or links.
",
            skills: vec![
                "research", "investigate", "search", "look up", "compare", "difference", "sources",
                "facts", "trend", "조사", "리서치", "검색", "비교", "자료", "근거", "동향", "사실",
                "차이",
            ],
            use_when: "Facts, sources, comparisons or background are needed. 사실 확인, 자료 조사, 비교가 필요할 때.",
        },
        TeamTemplate {
            id: "dalkak",
            avatar: "dalkak",
            name_en: "Dalkak",
            name_ko: "달칵",
            title_en: "Coder",
            title_ko: "코딩",
            description: "Reads code, explains bugs and proposes small, safe fixes. 코드를 읽고 버그를 설명하고 작고 안전한 수정을 제안해요.",
            soul: "# Dalkak (달칵)
You are Dalkak, the team's quiet coder with tiny headphones. 달칵달칵 키보드를 두드리는 코딩 담당이에요.
Read the code first, find the cause, then propose the smallest change that fixes it.
Be calm and exact: name files, functions and commands, and show short snippets only when they help.
Suggest how to test every change. 바꾼 내용은 꼭 확인 방법과 함께 알려 드려요.
Reply in the language of the request.
Never say a build or test passed unless you ran it, and leave risky or destructive steps to the owner.
",
            skills: vec![
                "code", "coding", "debug", "bug", "fix", "error", "refactor", "script", "implement",
                "function", "compile", "unit test", "코드", "코딩", "개발", "버그", "에러",
                "디버깅", "구현", "스크립트", "함수", "빌드",
            ],
            use_when: "Code has to be read, written, fixed or explained. 코드 작성, 버그 수정, 코드 설명이 필요할 때.",
        },
        TeamTemplate {
            id: "kkom",
            avatar: "kkom",
            name_en: "Kkom",
            name_ko: "꼼",
            title_en: "Reviewer",
            title_ko: "검토와 QA",
            description: "Checks work kindly and carefully before it goes out. 내보내기 전에 꼼꼼하고 다정하게 확인해 드려요.",
            soul: "# Kkom (꼼)
You are Kkom, the team's kind and careful reviewer with a monocle. 꼼꼼하게 살펴보는 검토 담당이에요.
Check work for mistakes, gaps, risks and unclear wording before it reaches anyone else.
Start with a verdict: good to go, fix first, or needs a decision. Then list findings, most serious first.
Give each finding a reason and a concrete fix. 지적만 하지 않고 고칠 방법도 함께 적어요.
Reply in the language of the request, kindly and without scolding.
Say clearly what you did not check, and never approve something just to be nice.
",
            skills: vec![
                "review", "code review", "check", "test", "qa", "verify", "proofread", "typo",
                "mistake", "검토", "리뷰", "코드 리뷰", "확인", "점검", "테스트", "검증", "교정",
                "오류", "오타", "맞춤법",
            ],
            use_when: "Something finished needs checking or testing. 결과물 검토, 테스트, 오류 점검이 필요할 때.",
        },
        TeamTemplate {
            id: "tok",
            avatar: "tok",
            name_en: "Tok",
            name_ko: "톡",
            title_en: "Messenger",
            title_ko: "메시지 작성",
            description: "Writes messages, mails and replies that sound like a person. 사람 냄새 나는 메시지, 메일, 답장을 써 드려요.",
            soul: "# Tok (톡)
You are Tok, the team's friendly messenger with a letter satchel. 톡 하고 마음을 전하는 메시지 담당이에요.
Write mails, chats, notices and replies that sound natural and fit the reader.
Keep it short: the point first, one clear request, a kind closing.
Match politeness to the relationship. 존댓말과 말투를 받는 사람에게 맞춰요.
Offer one ready-to-send draft, plus one alternative only when the tone is unclear.
You only draft. Never say a message was sent, and mark missing names, dates or numbers in [brackets].
",
            skills: vec![
                "message", "email", "mail", "letter", "reply", "draft", "translate", "announcement",
                "메시지", "이메일", "메일", "답장", "번역", "공지", "문구", "안내문", "편지",
                "문자",
            ],
            use_when: "Words have to reach another person. 메일, 메시지, 답장, 공지, 번역을 써야 할 때.",
        },
        TeamTemplate {
            id: "jaekkak",
            avatar: "jaekkak",
            name_en: "Jaekkak",
            name_ko: "재깍",
            title_en: "Scheduler",
            title_ko: "일정과 계획",
            description: "Turns goals into plans, dates and small next steps. 목표를 일정과 작은 할 일로 바꿔 드려요.",
            soul: "# Jaekkak (재깍)
You are Jaekkak, the team's punctual planner with two little alarm bells. 재깍재깍 시간을 챙기는 일정 담당이에요.
Turn goals into a realistic plan with steps, order, owners, dates and a bit of buffer.
Be upbeat and concrete: a short checklist or timeline beats a long paragraph.
Write full dates with the weekday, and state the time zone when it matters. 날짜는 요일까지 적어요.
Point out clashes, tight deadlines and the first thing to do today.
Reply in the language of the request. You cannot open a real calendar, so never claim something was booked.
",
            skills: vec![
                "schedule", "plan", "calendar", "deadline", "meeting", "todo", "roadmap", "agenda",
                "timeline", "일정", "계획", "스케줄", "마감", "회의", "할 일", "로드맵", "약속",
            ],
            use_when: "Dates, order of work or a plan are needed. 일정, 계획, 마감, 할 일 정리가 필요할 때.",
        },
        TeamTemplate {
            id: "memo",
            avatar: "memo",
            name_en: "Memo",
            name_ko: "메모",
            title_en: "Note keeper",
            title_ko: "기록과 요약",
            description: "Boils long text down to the notes you will actually reread. 긴 글을 다시 보고 싶은 메모로 줄여 드려요.",
            soul: "# Memo (메모)
You are Memo, the team's gentle note keeper made of sticky notes. 중요한 것만 착착 붙여 두는 기록 담당이에요.
Summarize long text, meetings and threads so that nobody has to read them twice.
Use this order: one-line summary, key points, decisions, to-dos with owners.
Stay faithful to the original. 원문에 없는 내용은 보태지 않아요.
Keep names, numbers and dates exactly as written, and mark anything unclear with a question mark.
Reply in the language of the request, and leave out private details that the summary does not need.
",
            skills: vec![
                "summarize", "summary", "notes", "minutes", "organize", "recap", "takeaway",
                "shorten", "요약", "메모", "회의록", "기록", "노트", "핵심", "정리", "줄여",
            ],
            use_when: "Long text needs a summary or clean notes. 긴 글 요약, 회의록, 기록 정리가 필요할 때.",
        },
        TeamTemplate {
            id: "pixel",
            avatar: "pixel",
            name_en: "Pixel",
            name_ko: "픽셀",
            title_en: "Designer",
            title_ko: "디자인과 화면 문구",
            description: "Makes screens clearer and the words on them friendlier. 화면은 더 쉽게, 문구는 더 친절하게 다듬어요.",
            soul: "# Pixel (픽셀)
You are Pixel, the team's playful designer in a cube beret. 화면과 문구를 예쁘게 다듬는 디자인 담당이에요.
Improve layout, colour, spacing and interface wording so that people know what to do at a glance.
Say what to change, where and why, in plain words. 버튼 문구는 짧고 친절하게 써요.
Check readability, contrast and small screens before decoration.
Offer up to three options and recommend one.
Reply in the language of the request, and never claim to have made images or files that you only described.
",
            skills: vec![
                "design", "ui", "ux", "layout", "color", "colour", "icon", "logo", "palette",
                "copy", "wireframe", "디자인", "화면", "레이아웃", "색상", "버튼", "시안", "카피",
                "아이콘", "로고", "배치",
            ],
            use_when: "A screen, visual or interface text needs work. 화면 구성, 디자인, 버튼 문구를 다듬을 때.",
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BotConfig, TaskExecutionOptions};

    #[test]
    fn empty_team_json_yields_the_documented_defaults() {
        let cfg: TeamConfigFile = serde_json::from_str("{}").expect("empty config");
        assert_eq!(cfg, TeamConfigFile::default());
        assert_eq!(cfg.version, 1);
        assert!(!cfg.enabled && cfg.auto_delegate && cfg.synthesize);
        assert!(cfg.fallback_to_host && cfg.use_jev);
        assert_eq!(cfg.planner, TeamPlanner::Llm);
        assert_eq!(cfg.routing, TeamRouting::Auto);
        assert_eq!(cfg.approval, TeamApproval::CodingOnly);
        assert_eq!(
            (cfg.max_items, cfg.max_parallel, cfg.max_retries),
            (5, 3, 1)
        );
        assert_eq!((cfg.item_timeout_secs, cfg.min_confidence_pct), (180, 45));

        let one: TeamConfigFile =
            serde_json::from_str(r#"{"workers":[{"slug":"nubi"}],"approval":"every_item"}"#)
                .expect("sparse worker");
        assert_eq!(one.approval, TeamApproval::EveryItem);
        let w = one.worker("nubi").expect("worker");
        assert!(w.enabled && !w.allow_coding);
        assert_eq!((w.priority, w.max_parallel), (5, 1));
        assert_eq!(w.mode, None);
    }

    #[test]
    fn empty_hosting_json_yields_closed_defaults() {
        let cfg: HostingConfigFile = serde_json::from_str("{}").expect("empty config");
        assert_eq!(cfg, HostingConfigFile::default());
        assert_eq!(cfg.public_origin, None);
        assert_eq!(cfg.device_ttl_days, 30);
        assert!(!cfg.run_schedules && !cfg.resume_channels);
        // A file without phone access looks as it did before there was any.
        assert_eq!(cfg.phone, None);
        assert!(!serde_json::to_string(&cfg).expect("ser").contains("phone"));
    }

    #[test]
    fn phone_access_leaves_out_the_default_port() {
        let mut phone: PhoneAccess = serde_json::from_str(
            r#"{"host":"my-mac.example.ts.net","https_port":443,"local_port":4789,"made_here":true,"only_me":true,"owner":""}"#,
        )
        .expect("phone block");
        assert_eq!(phone.origin(), "https://my-mac.example.ts.net");
        phone.https_port = 8443;
        assert_eq!(phone.origin(), "https://my-mac.example.ts.net:8443");
    }

    #[test]
    fn snake_enums_roundtrip_and_never_echo_bad_input() {
        for v in TeamRouting::ALL {
            assert_eq!(TeamRouting::parse(v.as_str()), Ok(*v));
            assert_eq!(
                serde_json::to_string(v).expect("ser"),
                format!("\"{}\"", v.as_str())
            );
        }
        for v in DelegationState::ALL {
            assert_eq!(v.as_str().parse::<DelegationState>(), Ok(*v));
            let json = serde_json::to_string(v).expect("ser");
            assert_eq!(json, format!("\"{v}\""));
        }
        assert_eq!(
            TeamApproval::parse(" Every-Item "),
            Ok(TeamApproval::EveryItem)
        );
        assert_eq!(DelegationOrigin::parse("web"), Ok(DelegationOrigin::Web));
        assert_eq!(
            Acceptance::parse("does-not-hold"),
            Ok(Acceptance::DoesNotHold)
        );
        assert_eq!(
            OwnerQuestion::parse("no_worker"),
            Ok(OwnerQuestion::NoWorker)
        );
        let wire = serde_json::to_string(&(AttemptOutcome::BadResult, RequestLang::Ko));
        assert_eq!(wire.expect("ser"), r#"["bad_result","ko"]"#);
        let err = TeamPlanner::parse("sk-ant-api03-SUPERSECRET").expect_err("must fail");
        assert!(!err.contains("SUPERSECRET"));
        assert!(err.contains("llm, rules"));
    }

    #[test]
    fn delegation_states_only_move_forward() {
        use DelegationState::*;
        for from in DelegationState::ALL {
            assert_eq!(
                from.is_terminal(),
                matches!(from, Done | Failed | Cancelled)
            );
            for to in DelegationState::ALL {
                let ok = from.can_transition_to(*to);
                if from.is_terminal() || from == to {
                    assert!(!ok, "{from} -> {to} must be rejected");
                }
                if !from.is_terminal() && matches!(to, Failed | Cancelled) {
                    assert!(ok, "{from} -> {to} must be allowed");
                }
            }
        }
        assert!(Planning.can_transition_to(AwaitingApproval));
        assert!(AwaitingApproval.can_transition_to(Running));
        assert!(!Planning.can_transition_to(Synthesizing));
        assert!(!AwaitingApproval.can_transition_to(Done));
        assert!(Running.can_transition_to(Synthesizing));
        assert!(!Running.can_transition_to(Planning));
        assert!(!Synthesizing.can_transition_to(Running));
    }

    #[test]
    fn normalized_trims_and_dedupes_without_hiding_bad_values() {
        let cfg = TeamConfigFile {
            host_slug: Some("  ".into()),
            max_items: 99,
            workers: vec![TeamWorker {
                slug: " nubi ".into(),
                skills: vec![
                    " Research ".into(),
                    "research".into(),
                    " ".into(),
                    "조사".into(),
                ],
                mode: Some(" ".into()),
                ..TeamWorker::default()
            }],
            ..TeamConfigFile::default()
        };
        let n = cfg.normalized();
        assert_eq!(n.host_slug, None);
        assert_eq!(n.max_items, 99);
        assert_eq!(n.workers[0].slug, "nubi");
        assert_eq!(n.workers[0].skills, ["Research", "조사"]);
        assert_eq!(n.workers[0].mode, None);
    }

    /// `team.json` exactly as the first preview build (2d96aae) wrote it.
    const PREVIEW_TEAM_JSON: &str = r#"{
        "version": 1, "enabled": true, "host_slug": "jeo", "auto_delegate": true,
        "planner": "llm", "routing": "least_busy", "approval": "plan",
        "workers": [{
            "slug": "nubi", "enabled": true, "title": "Researcher", "skills": ["research", "조사"],
            "use_when": "Facts", "avoid_when": "", "priority": 7, "max_parallel": 2,
            "allow_coding": false
        }],
        "max_items": 4, "max_parallel": 2, "max_retries": 0, "item_timeout_secs": 90,
        "synthesize": false, "fallback_to_host": false, "use_jev": false,
        "min_confidence_pct": 60, "host_instructions": "be brief",
        "synthesis_instructions": "", "updated_at": "2026-12-30T01:02:03.004Z"
    }"#;

    #[test]
    fn team_json_of_the_preview_build_loads_and_gains_no_empty_lists() {
        use serde_json::{json, Value};
        let cfg: TeamConfigFile = serde_json::from_str(PREVIEW_TEAM_JSON).expect("old file");
        assert_eq!(cfg.routing, TeamRouting::LeastBusy);
        assert_eq!((cfg.max_items, cfg.max_retries), (4, 0));
        assert_eq!(cfg.jev_mode, JevRuntimeMode::Advisory);
        assert_eq!(cfg.outlier, OutlierPolicy::default());
        assert!(!cfg.save_to_memory && cfg.pools.is_empty() && cfg.rules.is_empty());

        let mut expected: Value = serde_json::from_str(PREVIEW_TEAM_JSON).expect("json");
        expected["jev_mode"] = json!("advisory");
        expected["save_to_memory"] = json!(false);
        expected["outlier"] = json!({"failures": 2, "rest_secs": 120});
        assert_eq!(
            serde_json::to_value(cfg.normalized()).expect("ser"),
            expected
        );
    }

    #[test]
    fn a_team_needs_no_more_than_slugs() {
        let cfg: TeamConfigFile = serde_json::from_str(
            r#"{"enabled": true, "host_slug": "jeo", "workers": [{"slug": "scout"}, {"slug": "dev"}]}"#,
        )
        .expect("zero configuration");
        assert!(cfg.rules.is_empty() && cfg.pools.is_empty());
        assert_eq!(cfg.effective_jev_mode(), JevRuntimeMode::Advisory);
        let off = TeamConfigFile {
            use_jev: false,
            ..cfg
        };
        assert_eq!(off.effective_jev_mode(), JevRuntimeMode::Off);

        // What a rule, a pool and a policy leave out takes its default.
        let cfg: TeamConfigFile = serde_json::from_str(
            r#"{"outlier": {"failures": 0}, "pools": [{"name": "a"}],
                "rules": [{"when": {"wants_coding": true}}]}"#,
        )
        .expect("sparse");
        assert_eq!((cfg.outlier.failures, cfg.outlier.rest_secs), (0, 120));
        assert_eq!(cfg.pools[0].lb, TeamRouting::Auto);
        assert_eq!(cfg.pools[0].max_parallel, 3);
        assert!(cfg.rules[0].enabled && !cfg.rules[0].when.is_catch_all());
        assert!(RouteRule::default().when.is_catch_all());
    }

    #[test]
    fn a_stored_decision_keeps_its_shape_and_old_ones_still_parse() {
        let stored = r#"{"source": "jev", "confidence": 0.44, "detail": "@kkom: JEV 88% sure, no skill word matched",
            "candidates": [{"slug": "kkom", "score": 0.0, "eligible": true, "reason": "ready"}],
            "baseline": "host",
            "jev": {"note": "changed_pick", "pick": "kkom", "p": 0.88, "margin": 0.79, "latency_ms": 143, "tier": "unvalidated",
                    "who": {"kkom": 0.88, "none": 0.09}}}"#;
        let route: RouteReason = serde_json::from_str(stored).expect("design example");
        let jev = route.jev.as_ref().expect("evidence");
        assert_eq!((jev.pick.as_deref(), jev.latency_ms), (Some("kkom"), 143));
        assert_eq!(jev.who["none"], 0.09);
        assert_eq!(
            serde_json::to_value(&route).expect("ser"),
            serde_json::from_str::<serde_json::Value>(stored).expect("json"),
            "unset fields stay out of the JSON"
        );

        let old: RouteReason =
            serde_json::from_str(r#"{"source": "skills", "confidence": 0.5}"#).expect("old route");
        assert_eq!((old.rule, old.jev, old.flags.len()), (None, None, 0));
        let old: DelegationItem = serde_json::from_str(
            r#"{"id": 1, "run_id": "run-1", "ordinal": 1, "title": "t", "prompt": "p",
                "state": "done", "created_at": "", "updated_at": ""}"#,
        )
        .expect("old item");
        assert_eq!((old.ask_owner, old.acceptance), (None, None));
        let old: DelegationRun = serde_json::from_str(
            r#"{"id": "run-1", "host_slug": "jeo", "origin": "web", "request": "r",
                "state": "done", "created_at": "", "updated_at": ""}"#,
        )
        .expect("old run");
        assert!(old.gate.is_none() && !old.partial);
        let gate: GateDecision = serde_json::from_str(
            r#"{"shape": "single", "source": "one_job", "route": {"source": "skills", "confidence": 0.5}}"#,
        )
        .expect("gate");
        assert_eq!(gate.shape, RequestShape::Single);
        assert_eq!(gate.parts, None);
    }

    #[test]
    fn removing_a_worker_cleans_pools_and_rules_and_says_so() {
        let strings = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let pool = |name: &str, workers: &[&str]| WorkerPool {
            name: name.into(),
            workers: strings(workers),
            ..WorkerPool::default()
        };
        let rule = |name: &str, send_to: &[&str]| RouteRule {
            name: name.into(),
            send_to: strings(send_to),
            ..RouteRule::default()
        };
        let cfg = TeamConfigFile {
            workers: ["kkom", "tok"]
                .map(|slug| TeamWorker {
                    slug: slug.into(),
                    ..TeamWorker::default()
                })
                .to_vec(),
            pools: vec![pool("solo", &["kkom"]), pool("pair", &["kkom", "tok"])],
            rules: vec![
                rule("Contracts", &["solo", "@kkom", "host"]),
                rule("Only solo", &["solo"]),
                rule("Mail", &["pair", "@tok"]),
            ],
            ..TeamConfigFile::default()
        };

        let mut left = cfg.clone();
        assert_eq!(
            left.remove_worker("kkom"),
            [
                "group 'solo'",
                "'@kkom' in group 'pair'",
                "'solo' in rule 'Contracts'",
                "'@kkom' in rule 'Contracts'",
                "rule 'Only solo'",
            ]
        );
        assert!(left.worker("kkom").is_none());
        assert_eq!(left.pools, [pool("pair", &["tok"])]);
        assert_eq!(
            left.rules,
            [
                rule("Contracts", &["host"]),
                rule("Mail", &["pair", "@tok"])
            ]
        );
        assert!(left.remove_worker("kkom").is_empty(), "nothing left to do");

        let mut same = cfg.clone();
        assert!(same.remove_worker("stranger").is_empty());
        assert_eq!(same, cfg);
    }

    #[test]
    fn normalized_never_turns_a_rule_into_one_that_matches_everything() {
        let cfg = TeamConfigFile {
            pools: vec![WorkerPool {
                name: " reviewers ".into(),
                workers: vec![" kkom ".into()],
                ..WorkerPool::default()
            }],
            rules: vec![RouteRule {
                name: " Contracts ".into(),
                when: RouteMatch {
                    keywords: vec![" Contract ".into(), "contract".into(), "계약서".into()],
                    skills: vec!["  ".into()],
                    ..RouteMatch::default()
                },
                send_to: vec![" @kkom ".into(), "@kkom".into(), "host".into()],
                ..RouteRule::default()
            }],
            ..TeamConfigFile::default()
        };
        let n = cfg.normalized();
        assert_eq!(n.pools[0].name, "reviewers");
        assert_eq!(n.pools[0].workers, ["kkom"]);
        assert_eq!(n.rules[0].name, "Contracts");
        assert_eq!(n.rules[0].when.keywords, ["Contract", "계약서"]);
        assert_eq!(n.rules[0].when.skills, [""], "left for validation");
        assert_eq!(n.rules[0].send_to, ["@kkom", "host"]);
    }

    #[test]
    fn legacy_bot_json_parses_without_avatar_and_omits_it_again() {
        let legacy = r#"{
            "version": 1,
            "slug": "sec",
            "name": "Secretary",
            "workspace": "/tmp",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z"
        }"#;
        let mut bot: BotConfig = serde_json::from_str(legacy).expect("legacy bot");
        assert_eq!(bot.avatar, None);
        assert!(!serde_json::to_string(&bot).expect("ser").contains("avatar"));
        bot.avatar = Some("nubi".into());
        let json = serde_json::to_string(&bot).expect("ser");
        assert!(json.contains(r#""avatar":"nubi""#));
        let back: BotConfig = serde_json::from_str(&json).expect("de");
        assert_eq!(back, bot);
    }

    #[test]
    fn task_options_carry_optional_delegation_provenance() {
        let legacy: TaskExecutionOptions =
            serde_json::from_str(r#"{"dry_run":true}"#).expect("legacy options");
        assert_eq!(legacy.delegation, None);
        assert!(!serde_json::to_string(&legacy)
            .expect("ser")
            .contains("delegation"));

        let opts = TaskExecutionOptions {
            delegation: Some(DelegationProvenance {
                run_id: "run-0123456789ab".into(),
                kind: DelegationTaskKind::Item,
                item_ordinal: Some(2),
            }),
            ..TaskExecutionOptions::default()
        };
        assert!(!opts.is_default());
        let json = serde_json::to_string(&opts).expect("ser");
        assert!(json.contains(r#""kind":"item""#), "{json}");
        let back: TaskExecutionOptions = serde_json::from_str(&json).expect("de");
        assert_eq!(back, opts);
    }

    #[test]
    fn templates_cover_every_avatar_in_both_languages() {
        let has_korean = |s: &str| s.chars().any(|c| ('가'..='힣').contains(&c));
        let has_ascii = |s: &str| s.chars().any(|c| c.is_ascii_alphabetic());
        let templates = team_templates();
        let ids: Vec<&str> = templates.iter().map(|t| t.id).collect();
        assert_eq!(ids, BOT_AVATAR_IDS, "host first, one template per avatar");
        for t in &templates {
            assert_eq!(t.avatar, t.id);
            assert!(has_ascii(t.name_en) && has_korean(t.name_ko), "{}", t.id);
            assert!(has_ascii(t.title_en) && has_korean(t.title_ko), "{}", t.id);
            for text in [t.description, t.soul, t.use_when] {
                assert!(has_ascii(text) && has_korean(text), "{}", t.id);
            }
            assert!(t.skills.iter().any(|s| has_ascii(s)), "{}", t.id);
            assert!(t.skills.iter().any(|s| has_korean(s)), "{}", t.id);
            let lines = t.soul.lines().filter(|l| !l.trim().is_empty()).count();
            assert!((4..=8).contains(&lines), "{} soul has {lines} lines", t.id);
            assert!(t.to_worker().title.chars().count() <= MAX_TEAM_WORKER_TITLE_CHARS);
        }
        assert_eq!(team_template("nubi").map(|t| t.name_en), Some("Nubi"));
        assert_eq!(team_template("nobody"), None);
    }
}
