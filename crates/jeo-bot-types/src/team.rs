//! Hosted team contracts: the host bot's roster and settings (`team.json`), persisted
//! delegation runs, hosting settings (`hosting.json`), paired devices, bot avatars and the
//! starter bot templates. Data only; validation lives in `jeo_bot_policy::team`.

use crate::{AccessMode, AgentRole};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Avatar ids that exist as `/assets/avatars/<id>.webp`.
pub const BOT_AVATAR_IDS: [&str; 8] = [
    "jeo", "nubi", "dalkak", "kkom", "tok", "jaekkak", "memo", "pixel",
];

pub const TEAM_CONFIG_VERSION: u32 = 1;
pub const HOSTING_CONFIG_VERSION: u32 = 1;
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

    /// Trim free text, turn blank optionals into `None` and drop blank or repeated skills.
    /// Out-of-range values are kept so that validation can report them.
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
        out
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkerScore {
    pub slug: String,
    pub score: f64,
    pub eligible: bool,
    #[serde(default)]
    pub reason: String,
}

/// Why an item went to a worker. `source` is one of `skills`, `bm25`, `jev`, `host_pick`,
/// `least_busy`, `round_robin` or `fallback_host`; `candidates` is sorted best first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteReason {
    pub source: String,
    pub confidence: f64,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub candidates: Vec<WorkerScore>,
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
    /// `waiting` before a task exists, then the task's state; `skipped` when a dependency
    /// failed or the run ended first.
    pub state: String,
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
            updated_at: String::new(),
        }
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
                "research", "investigate", "search", "compare", "sources", "facts", "trend",
                "조사", "리서치", "검색", "비교", "자료", "근거", "동향",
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
                "code", "coding", "debug", "bug", "refactor", "script", "implement", "코드",
                "코딩", "개발", "버그", "디버깅", "구현", "스크립트",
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
                "review", "check", "test", "qa", "verify", "proofread", "검토", "리뷰", "확인",
                "점검", "테스트", "검증", "교정", "오류",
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
                "write", "message", "email", "mail", "reply", "translate", "announcement", "메시지",
                "이메일", "메일", "답장", "번역", "공지", "문구",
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
                "schedule", "plan", "calendar", "deadline", "meeting", "todo", "roadmap", "일정",
                "계획", "스케줄", "마감", "회의", "할 일", "로드맵",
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
                "summarize", "summary", "notes", "minutes", "organize", "recap", "요약", "메모",
                "회의록", "기록", "노트", "핵심",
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
                "design", "ui", "ux", "layout", "color", "copy", "wireframe", "디자인", "화면",
                "레이아웃", "색상", "버튼", "시안", "카피",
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
