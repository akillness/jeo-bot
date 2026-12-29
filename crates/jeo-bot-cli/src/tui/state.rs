use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use jeo_bot_bots::{EvolveOverview, SkillHitlAction};
use jeo_bot_types::{
    parse_execution_mode, AgentMail, AgentRole, ApiProviderStatus, AutomationRule, CliAgentKind,
    ExecutionMode, ItemDetail, ItemRecord, LoginRouterSnapshot, RouterConfig, RouterProfile,
    TaskActivityEvent, TaskCounts, TaskEventRecord, TaskRecord, TaskState, ThinkingLevel,
    WorkerDispatch, WorktreeListEntry,
};
use std::collections::BTreeMap;
use std::str::FromStr;

const MAX_EVENTS_PER_TASK: usize = 200;
const SPINNER_FRAMES: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlashCommandSpec {
    pub name: &'static str,
    pub args: &'static str,
    pub summary: &'static str,
}

pub const SLASH_COMMANDS: &[SlashCommandSpec] = &[
    SlashCommandSpec {
        name: "/model",
        args: "[router:<profile>|agent:<kind>[/<model>]|<provider>/<model>]",
        summary: "Switch execution mode or open model picker",
    },
    SlashCommandSpec {
        name: "/mode",
        args: "[router:<profile>|agent:<kind>[/<model>]|<provider>/<model>]",
        summary: "Alias of /model — switch active mode or open picker",
    },
    SlashCommandSpec {
        name: "/agents",
        args: "[refresh|capabilities <agent>]",
        summary: "Show CLI/ACP agents, capabilities, and sync model picker",
    },
    SlashCommandSpec {
        name: "/jev",
        args: "[status|backend <kind>|trace]",
        summary: "Inspect JEV backend, switch backend, or view Receipt v2 trace",
    },
    SlashCommandSpec {
        name: "/provider",
        args: "[list|refresh|select <provider> [model]]",
        summary: "Inspect or switch OAuth & API providers/models",
    },
    SlashCommandSpec {
        name: "/role",
        args: "[chat|coding]",
        summary: "Toggle composer role between chat and coding agent",
    },
    SlashCommandSpec {
        name: "/code",
        args: "<prompt>",
        summary: "Submit a workspace-scoped coding agent task",
    },
    SlashCommandSpec {
        name: "/thinking",
        args: "[auto|off|low|medium|high|max]",
        summary: "Set thinking effort or open thinking picker",
    },
    SlashCommandSpec {
        name: "/profile",
        args: "<default|fast|coding|reasoning|cheap|local>",
        summary: "Switch Smart Router profile",
    },
    SlashCommandSpec {
        name: "/tasks",
        args: "",
        summary: "Refresh task inbox",
    },
    SlashCommandSpec {
        name: "/status",
        args: "",
        summary: "Show active bot, mode, thinking, and memory stats",
    },
    SlashCommandSpec {
        name: "/confirm",
        args: "<id> <n>",
        summary: "Confirm task #<id> with 1-based option <n>",
    },
    SlashCommandSpec {
        name: "/cancel",
        args: "<id>",
        summary: "Cancel queued or running task #<id>",
    },
    SlashCommandSpec {
        name: "/followup",
        args: "<id> <prompt>",
        summary: "Submit a follow-up linked to task #<id>",
    },
    SlashCommandSpec {
        name: "/new",
        args: "",
        summary: "Start a fresh conversation context",
    },
    SlashCommandSpec {
        name: "/bot",
        args: "[slug]",
        summary: "Switch active bot or show current bot",
    },
    SlashCommandSpec {
        name: "/view",
        args: "<1..6|chat|tasks|skills|ontology|agents|cua>",
        summary: "Switch dashboard view (Alt+1..6 or F1..F6)",
    },
    SlashCommandSpec {
        name: "/lang",
        args: "<en|ko>",
        summary: "Switch TUI display language (English / Korean)",
    },
    SlashCommandSpec {
        name: "/workspace",
        args: "<dir>",
        summary: "Set coding workspace directory (scrubbed in UI)",
    },
    SlashCommandSpec {
        name: "/dry-run",
        args: "[on|off]",
        summary: "Toggle dry-run mode for this session",
    },
    SlashCommandSpec {
        name: "/account",
        args: "[list|select <agent> <id|label|system>]",
        summary: "List or switch jeo-bot managed CLI accounts",
    },
    SlashCommandSpec {
        name: "/skill",
        args: "<approve|reject|restore> <name>",
        summary: "Approve, reject, or restore a skill in Skills HITL",
    },
    SlashCommandSpec {
        name: "/ontology",
        args: "<rollback <ver>|confirm|cancel>",
        summary: "Two-step confirmed ontology rollback",
    },
    SlashCommandSpec {
        name: "/sync",
        args: "",
        summary: "Sync logged-in CLI agents into router.json",
    },
    SlashCommandSpec {
        name: "/cua",
        args: "",
        summary: "Open Browser & CUA Gate view and refresh stats",
    },
    SlashCommandSpec {
        name: "/items",
        args: "",
        summary: "Open Items Inbox & Needs-you decision cards",
    },
    SlashCommandSpec {
        name: "/item",
        args: "[list|show <id>]",
        summary: "Inspect items or open Items Inbox",
    },
    SlashCommandSpec {
        name: "/worktree",
        args: "[list|ps]",
        summary: "Open Worktrees & Workers view",
    },
    SlashCommandSpec {
        name: "/workers",
        args: "",
        summary: "List workers and 3-verdict liveness badges",
    },
    SlashCommandSpec {
        name: "/mail",
        args: "[<to> <subject> | <body>]",
        summary: "Open Agent Mail feed or send mail",
    },
    SlashCommandSpec {
        name: "/auto",
        args: "",
        summary: "Open Automations & Waits view",
    },
    SlashCommandSpec {
        name: "/watch-pr",
        args: "<owner/repo#n>",
        summary: "Create one-shot watch-pr wait automation",
    },
    SlashCommandSpec {
        name: "/session",
        args: "",
        summary: "Open persistent multi-turn provider sessions view",
    },
    SlashCommandSpec {
        name: "/plugin",
        args: "",
        summary: "Open Plugins v2 registry & integrity view",
    },
    SlashCommandSpec {
        name: "/tools",
        args: "",
        summary: "Open bot MCP tools & standalone skills view",
    },
    SlashCommandSpec {
        name: "/skills",
        args: "",
        summary: "Open standalone skills & fan-out view",
    },
    SlashCommandSpec {
        name: "/set-provider",
        args: "<provider> [model]",
        summary: "Set active bot target provider",
    },
    SlashCommandSpec {
        name: "/connectors",
        args: "",
        summary: "Open standalone connectors & auto skill binding view",
    },
    SlashCommandSpec {
        name: "/webhooks",
        args: "",
        summary: "Open signed webhooks & ledger FSM view",
    },
    SlashCommandSpec {
        name: "/suggestions",
        args: "",
        summary: "Open Look-Around & suggestions view",
    },
    SlashCommandSpec {
        name: "/look-around",
        args: "",
        summary: "Open read-only Look-Around & suggestions view",
    },
    SlashCommandSpec {
        name: "/tidy-up",
        args: "",
        summary: "Open Memory Tidy-Up, undo history & home chats view",
    },
    SlashCommandSpec {
        name: "/chats",
        args: "",
        summary: "Open per-person home chats & memory view",
    },
    SlashCommandSpec {
        name: "/new-chat",
        args: "",
        summary: "Open per-person home chats view",
    },
    SlashCommandSpec {
        name: "/visual",
        args: "",
        summary: "Open memory, home chats & inline HTML visuals list",
    },
    SlashCommandSpec {
        name: "/help",
        args: "",
        summary: "Show keybindings and slash commands",
    },
    SlashCommandSpec {
        name: "/quit",
        args: "",
        summary: "Exit the TUI",
    },
];

pub fn matching_slash_commands(input: &str) -> Vec<&'static SlashCommandSpec> {
    let trimmed = input.trim_start();
    if !trimmed.starts_with('/') {
        return Vec::new();
    }
    let token = trimmed
        .split_whitespace()
        .next()
        .unwrap_or("/")
        .to_ascii_lowercase();
    SLASH_COMMANDS
        .iter()
        .filter(|spec| spec.name.starts_with(&token))
        .collect()
}

pub fn should_use_tui(stdin_is_tty: bool, stdout_is_tty: bool, plain: bool, no_tui: bool) -> bool {
    stdin_is_tty && stdout_is_tty && !plain && !no_tui
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPane {
    Input,
    Sidebar,
    Main,
}

impl FocusPane {
    fn next(self) -> Self {
        match self {
            Self::Input => Self::Sidebar,
            Self::Sidebar => Self::Main,
            Self::Main => Self::Input,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::Input => Self::Main,
            Self::Sidebar => Self::Input,
            Self::Main => Self::Sidebar,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPickerItem {
    pub label: String,
    pub detail: String,
    pub mode: ExecutionMode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActiveModal {
    None,
    ModelPicker {
        items: Vec<ModelPickerItem>,
        selected: usize,
    },
    ThinkingPicker {
        selected: usize,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TuiView {
    #[default]
    Chat,
    Tasks,
    Skills,
    Ontology,
    AgentsJev,
    Cua,
    Items,
    Orch,
    Automations,
    Sessions,
    Plugins,
    ToolsSkills,
    Connectors,
    Webhooks,
    Suggestions,
    MemoryChats,
}

impl TuiView {
    pub const ALL: [Self; 16] = [
        Self::Chat,
        Self::Tasks,
        Self::Skills,
        Self::Ontology,
        Self::AgentsJev,
        Self::Cua,
        Self::Items,
        Self::Orch,
        Self::Automations,
        Self::Sessions,
        Self::Plugins,
        Self::ToolsSkills,
        Self::Connectors,
        Self::Webhooks,
        Self::Suggestions,
        Self::MemoryChats,
    ];

    pub const fn index(self) -> u8 {
        match self {
            Self::Chat => 1,
            Self::Tasks => 2,
            Self::Skills => 3,
            Self::Ontology => 4,
            Self::AgentsJev => 5,
            Self::Cua => 6,
            Self::Items => 7,
            Self::Orch => 8,
            Self::Automations => 9,
            Self::Sessions => 10,
            Self::Plugins => 11,
            Self::ToolsSkills => 12,
            Self::Connectors => 13,
            Self::Webhooks => 14,
            Self::Suggestions => 15,
            Self::MemoryChats => 16,
        }
    }

    pub const fn title(self, lang: TuiLang) -> &'static str {
        match (self, lang) {
            (Self::Chat, TuiLang::En) => "Chat",
            (Self::Tasks, TuiLang::En) => "Tasks",
            (Self::Skills, TuiLang::En) => "Skills",
            (Self::Ontology, TuiLang::En) => "Ontology",
            (Self::AgentsJev, TuiLang::En) => "Agents·JEV",
            (Self::Cua, TuiLang::En) => "CUA",
            (Self::Items, TuiLang::En) => "Items",
            (Self::Orch, TuiLang::En) => "Orch·WT",
            (Self::Automations, TuiLang::En) => "Auto",
            (Self::Sessions, TuiLang::En) => "Sessions",
            (Self::Plugins, TuiLang::En) => "Plugins",
            (Self::ToolsSkills, TuiLang::En) => "Tools·Skills",
            (Self::Connectors, TuiLang::En) => "Connectors",
            (Self::Webhooks, TuiLang::En) => "Webhooks",
            (Self::Suggestions, TuiLang::En) => "Suggestions",
            (Self::MemoryChats, TuiLang::En) => "Memory·Chats",
            (Self::Chat, TuiLang::Ko) => "대화",
            (Self::Tasks, TuiLang::Ko) => "작업·확인함",
            (Self::Skills, TuiLang::Ko) => "스킬 승인",
            (Self::Ontology, TuiLang::Ko) => "지식·온톨로지",
            (Self::AgentsJev, TuiLang::Ko) => "에이전트·계정·JEV",
            (Self::Cua, TuiLang::Ko) => "브라우저·CUA",
            (Self::Items, TuiLang::Ko) => "아이템",
            (Self::Orch, TuiLang::Ko) => "워크트리·워커",
            (Self::Automations, TuiLang::Ko) => "자동화",
            (Self::Sessions, TuiLang::Ko) => "세션",
            (Self::Plugins, TuiLang::Ko) => "플러그인",
            (Self::ToolsSkills, TuiLang::Ko) => "도구·스킬",
            (Self::Connectors, TuiLang::Ko) => "커넥터",
            (Self::Webhooks, TuiLang::Ko) => "웹훅",
            (Self::Suggestions, TuiLang::Ko) => "제안",
            (Self::MemoryChats, TuiLang::Ko) => "기억·대화방",
        }
    }
    pub const fn short_title(self, lang: TuiLang) -> &'static str {
        match (self, lang) {
            (Self::Chat, TuiLang::En) => "Chat",
            (Self::Tasks, TuiLang::En) => "Tasks",
            (Self::Skills, TuiLang::En) => "Skills",
            (Self::Ontology, TuiLang::En) => "Onto",
            (Self::AgentsJev, TuiLang::En) => "Agents",
            (Self::Cua, TuiLang::En) => "CUA",
            (Self::Items, TuiLang::En) => "Items",
            (Self::Orch, TuiLang::En) => "Orch",
            (Self::Automations, TuiLang::En) => "Auto",
            (Self::Sessions, TuiLang::En) => "Sess",
            (Self::Plugins, TuiLang::En) => "Plug",
            (Self::ToolsSkills, TuiLang::En) => "Tools",
            (Self::Connectors, TuiLang::En) => "Conn",
            (Self::Webhooks, TuiLang::En) => "Hook",
            (Self::Suggestions, TuiLang::En) => "Sugg",
            (Self::MemoryChats, TuiLang::En) => "Mem",
            (Self::Chat, TuiLang::Ko) => "대화",
            (Self::Tasks, TuiLang::Ko) => "작업",
            (Self::Skills, TuiLang::Ko) => "스킬",
            (Self::Ontology, TuiLang::Ko) => "지식",
            (Self::AgentsJev, TuiLang::Ko) => "계정",
            (Self::Cua, TuiLang::Ko) => "CUA",
            (Self::Items, TuiLang::Ko) => "아이템",
            (Self::Orch, TuiLang::Ko) => "워커",
            (Self::Automations, TuiLang::Ko) => "자동",
            (Self::Sessions, TuiLang::Ko) => "세션",
            (Self::Plugins, TuiLang::Ko) => "플러",
            (Self::ToolsSkills, TuiLang::Ko) => "도구",
            (Self::Connectors, TuiLang::Ko) => "연결",
            (Self::Webhooks, TuiLang::Ko) => "웹훅",
            (Self::Suggestions, TuiLang::Ko) => "제안",
            (Self::MemoryChats, TuiLang::Ko) => "기억",
        }
    }
}

impl FromStr for TuiView {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "1" | "chat" | "code" | "coding" => Ok(Self::Chat),
            "2" | "tasks" | "task" | "inbox" | "queue" => Ok(Self::Tasks),
            "3" | "skills" | "skill" | "hitl" => Ok(Self::Skills),
            "4" | "ontology" | "kg" | "knowledge" => Ok(Self::Ontology),
            "5" | "agents" | "agent" | "accounts" | "account" | "jev" | "router" => {
                Ok(Self::AgentsJev)
            }
            "6" | "cua" | "browser" => Ok(Self::Cua),
            "7" | "items" | "item" => Ok(Self::Items),
            "8" | "orch" | "worktree" | "worktrees" | "workers" | "mail" => Ok(Self::Orch),
            "9" | "auto" | "automations" | "waits" => Ok(Self::Automations),
            "10" | "sessions" | "session" => Ok(Self::Sessions),
            "11" | "plugins" | "plugin" => Ok(Self::Plugins),
            "12" | "tools" | "tool" | "bot-tools" => Ok(Self::ToolsSkills),
            "13" | "connectors" | "connector" => Ok(Self::Connectors),
            "14" | "webhooks" | "webhook" => Ok(Self::Webhooks),
            "15" | "suggestions" | "look-around" => Ok(Self::Suggestions),
            "16" | "memory" | "chats" | "tidy-up" => Ok(Self::MemoryChats),
            _ => Err(
                "invalid view (expected: 1..16, chat, tasks, skills, ontology, agents, cua, items, orch, auto, sessions, plugins, tools, connectors, webhooks, suggestions, memory)"
                    .to_string(),
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TuiLang {
    #[default]
    En,
    Ko,
}

impl FromStr for TuiLang {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "en" | "english" => Ok(Self::En),
            "ko" | "kr" | "korean" | "한국어" => Ok(Self::Ko),
            _ => Err("invalid language (expected: en, ko)".to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TaskFilter {
    #[default]
    All,
    NeedsConfirm,
    Running,
    Done,
}

impl TaskFilter {
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::NeedsConfirm,
            Self::NeedsConfirm => Self::Running,
            Self::Running => Self::Done,
            Self::Done => Self::All,
        }
    }

    pub const fn label(self, lang: TuiLang) -> &'static str {
        match (self, lang) {
            (Self::All, TuiLang::En) => "All",
            (Self::NeedsConfirm, TuiLang::En) => "Needs Confirm",
            (Self::Running, TuiLang::En) => "Running",
            (Self::Done, TuiLang::En) => "Done",
            (Self::All, TuiLang::Ko) => "전체",
            (Self::NeedsConfirm, TuiLang::Ko) => "확인 필요",
            (Self::Running, TuiLang::Ko) => "실행 중",
            (Self::Done, TuiLang::Ko) => "완료",
        }
    }

    pub const fn short_label(self, lang: TuiLang) -> &'static str {
        match (self, lang) {
            (Self::All, TuiLang::En) => "All",
            (Self::NeedsConfirm, TuiLang::En) => "Confirm",
            (Self::Running, TuiLang::En) => "Run",
            (Self::Done, TuiLang::En) => "Done",
            (Self::All, TuiLang::Ko) => "전체",
            (Self::NeedsConfirm, TuiLang::Ko) => "확인",
            (Self::Running, TuiLang::Ko) => "실행",
            (Self::Done, TuiLang::Ko) => "완료",
        }
    }

    pub fn matches(self, state: TaskState) -> bool {
        match self {
            Self::All => true,
            Self::NeedsConfirm => state == TaskState::NeedsConfirm,
            Self::Running => matches!(state, TaskState::Queued | TaskState::Running),
            Self::Done => state.is_terminal(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiAction {
    SubmitPrompt {
        prompt: String,
    },
    SubmitCodingPrompt {
        prompt: String,
    },
    FollowUp {
        task_id: u64,
        prompt: String,
    },
    ConfirmTask {
        task_id: u64,
        choice_index: usize,
    },
    CancelTask {
        task_id: u64,
    },
    SetMode(ExecutionMode),
    SetRole(AgentRole),
    SetThinking(ThinkingLevel),
    ShowAgents {
        refresh: bool,
    },
    ShowAgentCapabilities {
        agent: CliAgentKind,
    },
    ClearAccountCooldown {
        agent: CliAgentKind,
        account: Option<String>,
    },
    ShowJevTrace,
    SetJevBackend {
        backend: jeo_bot_types::JevBackendKind,
    },
    ShowProviders {
        refresh: bool,
    },
    SelectProvider {
        provider: String,
        model: Option<String>,
    },
    SwitchBot(Option<String>),
    NewConversation,
    RefreshTasks,
    RefreshEvolve,
    ToggleDryRun,
    SetWorkspace(String),
    SelectManagedAccount {
        agent: CliAgentKind,
        account: String,
    },
    SyncRouter,
    SkillDecision {
        skill_name: String,
        action: SkillHitlAction,
        expected_sha256: String,
    },
    SkillRestore {
        batch_id: String,
        expected_sha256: String,
    },
    RollbackOntology {
        target_version: i64,
    },
    RefreshWave1,
    RefreshWave3,
    RefreshWave4,
    SetBotProviderQuick {
        provider: String,
        model: Option<String>,
    },
    AnswerItemQuestion {
        item_id: u64,
        question_id: u64,
        selected_options: Vec<u32>,
        custom_text: Option<String>,
    },
    WatchPrQuick {
        pr_ref: String,
    },
    MailSendQuick {
        to: String,
        subject: String,
        body: String,
    },
    SyncExternal,
    ShowStatus,
    ShowHelp,
    Quit,
}

pub struct TuiApp {
    pub active_bot: String,
    pub dry_run: bool,
    pub mode: ExecutionMode,
    pub role: AgentRole,
    pub coding_workspace: Option<String>,
    pub managed_account: Option<String>,
    pub agents_snapshot: Option<LoginRouterSnapshot>,
    pub api_providers: Vec<ApiProviderStatus>,
    pub evolve_overview: Option<EvolveOverview>,
    pub active_view: TuiView,
    pub lang: TuiLang,
    pub task_filter: TaskFilter,
    pub skill_cursor: usize,
    pub ontology_cursor: usize,
    pub agent_cursor: usize,
    pub account_cursor: usize,
    pub cua_scroll: u16,
    pub pending_rollback_version: Option<i64>,
    pub thinking: ThinkingLevel,
    pub thinking_source: String,
    pub memory_core_lines: usize,
    pub memory_recall_count: usize,
    pub token_saved_pct: Option<u8>,
    pub tasks: Vec<TaskRecord>,
    pub task_events: BTreeMap<u64, Vec<TaskEventRecord>>,
    pub selected_task_idx: usize,
    pub tasks_view_idx: usize,
    pub counts: TaskCounts,
    pub confirm_cursor: usize,
    pub body_scroll: u16,
    pub focus: FocusPane,
    pub modal: ActiveModal,
    pub model_choices: Vec<ModelPickerItem>,
    pub input: String,
    pub cursor_chars: usize,
    pub notice: Option<String>,
    pub spinner_frame: usize,
    pub should_quit: bool,
    pub available_bots: Vec<String>,
    pub items: Vec<ItemRecord>,
    pub item_details_by_id: BTreeMap<u64, ItemDetail>,
    pub selected_item_detail: Option<ItemDetail>,
    pub item_cursor: usize,
    pub item_option_cursor: usize,
    pub item_multi_selected: Vec<u32>,
    pub worktrees: Vec<WorktreeListEntry>,
    pub workers: Vec<WorkerDispatch>,
    pub agent_mail: Vec<AgentMail>,
    pub automations: Vec<AutomationRule>,
    pub sessions: Vec<jeo_bot_types::ProviderSessionRecord>,
    pub plugins: Vec<jeo_bot_types::PluginRegistryRecord>,
    pub bot_tools: Vec<jeo_bot_types::BotMcpToolRecord>,
    pub standalone_skills: Vec<jeo_bot_kg::StandaloneSkillSummary>,
    pub connectors: Vec<jeo_bot_types::ConnectorBinding>,
    pub webhooks: Vec<jeo_bot_types::WebhookHookRecord>,
    pub suggestions: Vec<jeo_bot_types::BotSuggestion>,
    pub memory_history: Vec<jeo_bot_types::MemoryHistoryRecord>,
    pub home_chats: Vec<jeo_bot_types::BotHomeChat>,
    pub inline_visuals: Vec<String>,
}

impl TuiApp {
    pub fn new(
        active_bot: impl Into<String>,
        dry_run: bool,
        mode: ExecutionMode,
        thinking: ThinkingLevel,
        thinking_source: impl Into<String>,
    ) -> Self {
        Self {
            active_bot: active_bot.into(),
            dry_run,
            mode,
            role: AgentRole::Chat,
            coding_workspace: None,
            managed_account: None,
            agents_snapshot: None,
            api_providers: Vec::new(),
            evolve_overview: None,
            active_view: TuiView::Chat,
            lang: TuiLang::En,
            task_filter: TaskFilter::All,
            skill_cursor: 0,
            ontology_cursor: 0,
            agent_cursor: 0,
            account_cursor: 0,
            cua_scroll: 0,
            pending_rollback_version: None,
            thinking,
            thinking_source: thinking_source.into(),
            memory_core_lines: 0,
            memory_recall_count: 0,
            token_saved_pct: None,
            tasks: Vec::new(),
            task_events: BTreeMap::new(),
            selected_task_idx: 0,
            tasks_view_idx: 0,
            counts: TaskCounts::default(),
            confirm_cursor: 0,
            body_scroll: 0,
            focus: FocusPane::Input,
            modal: ActiveModal::None,
            model_choices: Vec::new(),
            input: String::new(),
            cursor_chars: 0,
            notice: None,
            spinner_frame: 0,
            should_quit: false,
            available_bots: Vec::new(),
            items: Vec::new(),
            item_details_by_id: BTreeMap::new(),
            selected_item_detail: None,
            item_cursor: 0,
            item_option_cursor: 0,
            item_multi_selected: Vec::new(),
            worktrees: Vec::new(),
            workers: Vec::new(),
            agent_mail: Vec::new(),
            automations: Vec::new(),
            sessions: Vec::new(),
            plugins: Vec::new(),
            bot_tools: Vec::new(),
            standalone_skills: Vec::new(),
            connectors: Vec::new(),
            webhooks: Vec::new(),
            suggestions: Vec::new(),
            memory_history: Vec::new(),
            home_chats: Vec::new(),
            inline_visuals: Vec::new(),
        }
    }

    pub fn apply_agents_snapshot(&mut self, snap: LoginRouterSnapshot) {
        let agent_items = agent_picker_items_from_snapshot(&snap);
        self.model_choices
            .retain(|item| !matches!(item.mode, ExecutionMode::Agent { .. }));
        let mut merged = agent_items;
        merged.append(&mut self.model_choices);
        self.model_choices = merged;
        let total_rows = snap.agents.len() + self.api_providers.len();
        if total_rows == 0 {
            self.agent_cursor = 0;
        } else {
            self.agent_cursor = self.agent_cursor.min(total_rows - 1);
        }
        self.agents_snapshot = Some(snap);
    }

    pub fn apply_providers_snapshot(
        &mut self,
        snap: LoginRouterSnapshot,
        api_providers: Vec<ApiProviderStatus>,
        router_cfg: Option<&RouterConfig>,
    ) {
        self.model_choices = build_picker_items_unified(router_cfg, Some(&snap), &api_providers);
        let total_rows = snap.agents.len() + api_providers.len();
        if total_rows == 0 {
            self.agent_cursor = 0;
        } else {
            self.agent_cursor = self.agent_cursor.min(total_rows - 1);
        }
        self.agents_snapshot = Some(snap);
        self.api_providers = api_providers;
    }

    pub fn replace_tasks(&mut self, tasks: Vec<TaskRecord>) {
        let prev_id = self.selected_task().map(|t| t.id);
        let prev_filtered_id = self.filtered_tasks().get(self.tasks_view_idx).map(|t| t.id);
        self.tasks = tasks;
        if let Some(id) = prev_id {
            if let Some(idx) = self.tasks.iter().position(|t| t.id == id) {
                self.selected_task_idx = idx;
            } else {
                self.clamp_selected_task();
                self.confirm_cursor = 0;
                self.body_scroll = 0;
            }
        } else {
            self.clamp_selected_task();
        }
        let filtered_len = self.filtered_tasks().len();
        if let Some(fid) = prev_filtered_id {
            if let Some(pos) = self.filtered_tasks().iter().position(|t| t.id == fid) {
                self.tasks_view_idx = pos;
            } else {
                self.tasks_view_idx = self.tasks_view_idx.min(filtered_len.saturating_sub(1));
                self.confirm_cursor = 0;
                self.body_scroll = 0;
            }
        } else {
            self.tasks_view_idx = self.tasks_view_idx.min(filtered_len.saturating_sub(1));
        }
        self.clamp_confirm_cursor();
        self.recompute_counts();
    }

    pub fn filtered_tasks(&self) -> Vec<&TaskRecord> {
        self.tasks
            .iter()
            .filter(|t| self.task_filter.matches(t.state))
            .collect()
    }

    pub fn switch_view(&mut self, view: TuiView) -> Vec<TuiAction> {
        self.active_view = view;
        self.pending_rollback_version = None;
        self.focus = if view == TuiView::Chat {
            FocusPane::Input
        } else {
            FocusPane::Main
        };
        if view == TuiView::Tasks {
            let flen = self.filtered_tasks().len();
            self.tasks_view_idx = self.tasks_view_idx.min(flen.saturating_sub(1));
            self.clamp_confirm_cursor();
        }
        self.set_notice(format!("View [{}] {}", view.index(), view.title(self.lang)));
        match view {
            TuiView::Skills | TuiView::Ontology | TuiView::Cua => {
                vec![TuiAction::RefreshEvolve]
            }
            TuiView::AgentsJev => vec![
                TuiAction::ShowAgents { refresh: false },
                TuiAction::RefreshEvolve,
            ],
            TuiView::Tasks => vec![TuiAction::RefreshTasks],
            TuiView::Items | TuiView::Orch | TuiView::Automations => {
                vec![TuiAction::RefreshWave1]
            }
            TuiView::Sessions | TuiView::Plugins | TuiView::ToolsSkills => {
                vec![TuiAction::RefreshWave3]
            }
            TuiView::Connectors
            | TuiView::Webhooks
            | TuiView::Suggestions
            | TuiView::MemoryChats => {
                vec![TuiAction::RefreshWave4]
            }
            TuiView::Chat => Vec::new(),
        }
    }

    pub fn selected_task(&self) -> Option<&TaskRecord> {
        if self.active_view == TuiView::Tasks {
            self.filtered_tasks().get(self.tasks_view_idx).copied()
        } else {
            self.tasks.get(self.selected_task_idx)
        }
    }

    pub fn spinner_char(&self) -> char {
        SPINNER_FRAMES[self.spinner_frame % SPINNER_FRAMES.len()]
    }

    pub fn tick_spinner(&mut self) {
        self.spinner_frame = self.spinner_frame.wrapping_add(1);
    }

    pub fn recompute_counts(&mut self) {
        let mut counts = TaskCounts::default();
        for task in &self.tasks {
            match task.state {
                TaskState::Queued => counts.queued = counts.queued.saturating_add(1),
                TaskState::Running => counts.running = counts.running.saturating_add(1),
                TaskState::NeedsConfirm => {
                    counts.needs_confirm = counts.needs_confirm.saturating_add(1);
                }
                TaskState::Done => counts.done = counts.done.saturating_add(1),
                TaskState::Failed => counts.failed = counts.failed.saturating_add(1),
                TaskState::Cancelled => counts.cancelled = counts.cancelled.saturating_add(1),
            }
        }
        self.counts = counts;
    }

    pub fn apply_event(&mut self, ev: TaskActivityEvent) {
        // Background task updates must never alter `self.input` or `self.cursor_chars`.
        match ev {
            TaskActivityEvent::Submitted(record) => {
                let id = record.id;
                let title = single_line(&record.title);
                self.upsert_task(record);
                self.set_notice(format!("Submitted #{id}: {title}"));
            }
            TaskActivityEvent::Updated(record) => {
                let id = record.id;
                let prev_fallbacks = self
                    .tasks
                    .iter()
                    .find(|t| t.id == id)
                    .map_or(0, |t| t.fallback_count);
                let fallbacks = record.fallback_count;
                let stage = single_line(&record.stage);
                let state = record.state;
                self.upsert_task(record);
                if fallbacks > prev_fallbacks {
                    self.set_notice(format!("Task #{id} fallback ↺{fallbacks}"));
                } else if !stage.is_empty() && state == TaskState::Running {
                    self.set_notice(format!("Task #{id} [{stage}]"));
                }
            }
            TaskActivityEvent::Event(event) => {
                let task_id = event.task_id;
                let msg = single_line(&event.message);
                let entry = self.task_events.entry(task_id).or_default();
                entry.push(event);
                if entry.len() > MAX_EVENTS_PER_TASK {
                    let excess = entry.len() - MAX_EVENTS_PER_TASK;
                    entry.drain(0..excess);
                }
                self.set_notice(format!("#{task_id}: {msg}"));
            }
            TaskActivityEvent::NeedsConfirm(record) => {
                let id = record.id;
                self.upsert_task(record);
                self.set_notice(format!(
                    "Task #{id} needs confirmation — /confirm {id} <n> or Up/Down + Enter"
                ));
            }
            TaskActivityEvent::Completed(record) => {
                let id = record.id;
                self.upsert_task(record);
                self.set_notice(format!("Task #{id} completed"));
            }
            TaskActivityEvent::Failed(record) => {
                let id = record.id;
                self.upsert_task(record);
                self.set_notice(format!("Task #{id} failed"));
            }
            TaskActivityEvent::Cancelled(record) => {
                let id = record.id;
                self.upsert_task(record);
                self.set_notice(format!("Task #{id} cancelled"));
            }
        }
        self.clamp_confirm_cursor();
        self.recompute_counts();
    }

    /// Append externally polled `task_events` without duplicating IDs or touching composer input.
    pub fn ingest_external_events(&mut self, events: Vec<TaskEventRecord>) {
        for ev in events {
            let entry = self.task_events.entry(ev.task_id).or_default();
            if entry.iter().any(|existing| existing.id == ev.id) {
                continue;
            }
            entry.push(ev);
            if entry.len() > MAX_EVENTS_PER_TASK {
                let excess = entry.len() - MAX_EVENTS_PER_TASK;
                entry.drain(0..excess);
            }
        }
    }

    pub fn open_model_picker(&mut self) {
        let mut items: Vec<ModelPickerItem> = RouterProfile::ALL
            .iter()
            .copied()
            .map(|profile| {
                let mode = ExecutionMode::Router { profile };
                ModelPickerItem {
                    label: mode.to_string(),
                    detail: router_profile_detail(profile).to_string(),
                    mode,
                }
            })
            .collect();

        for choice in &self.model_choices {
            if !items.iter().any(|existing| existing.mode == choice.mode) {
                items.push(choice.clone());
            }
        }

        let selected = items
            .iter()
            .position(|item| item.mode == self.mode)
            .unwrap_or(0);
        self.modal = ActiveModal::ModelPicker { items, selected };
    }

    pub fn open_thinking_picker(&mut self) {
        let selected = ThinkingLevel::ALL
            .iter()
            .position(|lvl| *lvl == self.thinking)
            .unwrap_or(0);
        self.modal = ActiveModal::ThinkingPicker { selected };
    }

    pub fn input_before_cursor(&self) -> &str {
        let end = char_to_byte_idx(&self.input, self.cursor_chars);
        &self.input[..end]
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Vec<TuiAction> {
        if key.kind == KeyEventKind::Release {
            return Vec::new();
        }

        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);

        if ctrl && matches!(key.code, KeyCode::Char('c' | 'C')) {
            self.should_quit = true;
            return vec![TuiAction::Quit];
        }

        if ctrl && matches!(key.code, KeyCode::Char('m' | 'M')) {
            if matches!(self.modal, ActiveModal::ModelPicker { .. }) {
                self.modal = ActiveModal::None;
            } else {
                self.open_model_picker();
            }
            return Vec::new();
        }

        if ctrl && matches!(key.code, KeyCode::Char('t' | 'T')) {
            if matches!(self.modal, ActiveModal::ThinkingPicker { .. }) {
                self.modal = ActiveModal::None;
            } else {
                self.open_thinking_picker();
            }
            return Vec::new();
        }

        if ctrl && matches!(key.code, KeyCode::Char('b' | 'B')) && !self.available_bots.is_empty() {
            let cur = self
                .available_bots
                .iter()
                .position(|b| b == &self.active_bot)
                .unwrap_or(0);
            let next = self.available_bots[(cur + 1) % self.available_bots.len()].clone();
            return vec![TuiAction::SwitchBot(Some(next))];
        }

        if let KeyCode::F(n @ 1..=9) = key.code {
            return self.switch_view(TuiView::ALL[(n - 1) as usize]);
        }

        match &mut self.modal {
            ActiveModal::ModelPicker { items, selected } => {
                match key.code {
                    KeyCode::Esc => {
                        self.modal = ActiveModal::None;
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        *selected = selected.saturating_sub(1);
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        if !items.is_empty() {
                            *selected = (*selected + 1).min(items.len() - 1);
                        }
                    }
                    KeyCode::Enter => {
                        if let Some(choice) = items.get(*selected) {
                            let mode = choice.mode.clone();
                            self.mode = mode.clone();
                            self.modal = ActiveModal::None;
                            self.set_notice(format!("Mode set to {mode}"));
                            return vec![TuiAction::SetMode(mode)];
                        }
                        self.modal = ActiveModal::None;
                    }
                    _ => {}
                }
                return Vec::new();
            }
            ActiveModal::ThinkingPicker { selected } => {
                match key.code {
                    KeyCode::Esc => {
                        self.modal = ActiveModal::None;
                    }
                    KeyCode::Up | KeyCode::Char('k') => {
                        *selected = selected.saturating_sub(1);
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        *selected = (*selected + 1).min(ThinkingLevel::ALL.len() - 1);
                    }
                    KeyCode::Enter => {
                        let lvl = ThinkingLevel::ALL[*selected];
                        self.thinking = lvl;
                        self.thinking_source = "session".to_string();
                        self.modal = ActiveModal::None;
                        self.set_notice(format!("Thinking set to {lvl} (session)"));
                        return vec![TuiAction::SetThinking(lvl)];
                    }
                    _ => {}
                }
                return Vec::new();
            }
            ActiveModal::None => {}
        }

        if alt {
            if let KeyCode::Char(ch @ '1'..='9') = key.code {
                let idx = usize::from((ch as u8) - b'1');
                return self.switch_view(TuiView::ALL[idx]);
            }
        }

        if key.code == KeyCode::Esc {
            if self.pending_rollback_version.is_some() {
                self.pending_rollback_version = None;
                self.set_notice("Ontology rollback cancelled");
                return Vec::new();
            }
            self.focus = FocusPane::Input;
            return Vec::new();
        }

        if key.code == KeyCode::Tab {
            if self.focus == FocusPane::Input
                && self.input.starts_with('/')
                && !self.input.contains(' ')
            {
                if let Some(first) = matching_slash_commands(&self.input).first() {
                    self.input = if first.args.is_empty() {
                        first.name.to_string()
                    } else {
                        format!("{} ", first.name)
                    };
                    self.cursor_chars = self.input.chars().count();
                    return Vec::new();
                }
            }
            self.focus = self.focus.next();
            return Vec::new();
        }

        if key.code == KeyCode::BackTab {
            self.focus = self.focus.prev();
            return Vec::new();
        }

        // L9: Allow typing slash commands immediately from non-Input views without pressing Esc.
        if self.focus != FocusPane::Input && !ctrl && !alt && key.code == KeyCode::Char('/') {
            self.focus = FocusPane::Input;
            self.insert_char('/');
            return Vec::new();
        }

        match self.focus {
            FocusPane::Sidebar => self.handle_sidebar_key(key),
            FocusPane::Main => self.handle_main_key(key),
            FocusPane::Input => self.handle_input_key(key, ctrl, alt),
        }
    }

    fn handle_sidebar_key(&mut self, key: KeyEvent) -> Vec<TuiAction> {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                if self.selected_task_idx > 0 {
                    self.selected_task_idx -= 1;
                    self.confirm_cursor = 0;
                    self.body_scroll = 0;
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.selected_task_idx + 1 < self.tasks.len() {
                    self.selected_task_idx += 1;
                    self.confirm_cursor = 0;
                    self.body_scroll = 0;
                }
            }
            KeyCode::Char('x') => {
                if let Some(task) = self.selected_task() {
                    if !task.state.is_terminal() {
                        return vec![TuiAction::CancelTask { task_id: task.id }];
                    }
                    self.set_notice(format!("Task #{} is already {}", task.id, task.state));
                }
            }
            KeyCode::Enter => {
                if !self.tasks.is_empty() {
                    self.focus = FocusPane::Main;
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn handle_main_key(&mut self, key: KeyEvent) -> Vec<TuiAction> {
        match self.active_view {
            TuiView::Tasks => return self.handle_tasks_view_key(key),
            TuiView::Skills => return self.handle_skills_view_key(key),
            TuiView::Ontology => return self.handle_ontology_view_key(key),
            TuiView::AgentsJev => return self.handle_agents_view_key(key),
            TuiView::Cua => return self.handle_cua_view_key(key),
            TuiView::Items => return self.handle_items_view_key(key),
            TuiView::Orch | TuiView::Automations => {
                if matches!(key.code, KeyCode::Char('r' | 'R')) {
                    return vec![TuiAction::RefreshWave1];
                }
                return Vec::new();
            }
            TuiView::Sessions | TuiView::Plugins | TuiView::ToolsSkills => {
                if matches!(key.code, KeyCode::Char('r' | 'R')) {
                    return vec![TuiAction::RefreshWave3];
                }
                return Vec::new();
            }
            TuiView::Connectors
            | TuiView::Webhooks
            | TuiView::Suggestions
            | TuiView::MemoryChats => {
                if matches!(key.code, KeyCode::Char('r' | 'R')) {
                    return vec![TuiAction::RefreshWave4];
                }
                return Vec::new();
            }
            TuiView::Chat => {}
        }
        let confirm_target = self.selected_confirm_target();
        if let Some((task_id, options_len)) = confirm_target {
            match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.confirm_cursor = self.confirm_cursor.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.confirm_cursor = (self.confirm_cursor + 1).min(options_len - 1);
                }
                KeyCode::Enter => {
                    let choice_index = self.confirm_cursor.min(options_len - 1);
                    return vec![TuiAction::ConfirmTask {
                        task_id,
                        choice_index,
                    }];
                }
                _ => {}
            }
            return Vec::new();
        }

        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.body_scroll = self.body_scroll.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.body_scroll = self.body_scroll.saturating_add(1);
            }
            KeyCode::PageUp => {
                self.body_scroll = self.body_scroll.saturating_sub(8);
            }
            KeyCode::PageDown => {
                self.body_scroll = self.body_scroll.saturating_add(8);
            }
            _ => {}
        }
        Vec::new()
    }

    pub fn active_item_detail(&self) -> Option<&ItemDetail> {
        if let Some(cur) = self.items.get(self.item_cursor) {
            if let Some(d) = self.item_details_by_id.get(&cur.id) {
                return Some(d);
            }
        }
        self.selected_item_detail.as_ref()
    }

    pub fn clamp_item_cursors(&mut self) {
        self.item_cursor = self.item_cursor.min(self.items.len().saturating_sub(1));
        let opt_len = self
            .active_item_detail()
            .and_then(|d| d.questions.iter().find(|q| q.status == "open"))
            .map(|q| q.options.len())
            .unwrap_or(0);
        if opt_len > 0 {
            self.item_option_cursor = self.item_option_cursor.min(opt_len.saturating_sub(1));
        } else {
            self.item_option_cursor = 0;
        }
    }

    fn handle_items_view_key(&mut self, key: KeyEvent) -> Vec<TuiAction> {
        let open_q = self.active_item_detail().and_then(|d| {
            d.questions
                .iter()
                .find(|q| q.status == "open")
                .map(|q| (d.item.id, q.id, q.options.len(), q.multi))
        });
        match key.code {
            KeyCode::Tab | KeyCode::Char('n' | 'N') => {
                if self.items.len() > 1 {
                    self.item_cursor = (self.item_cursor + 1) % self.items.len();
                    self.item_option_cursor = 0;
                    self.item_multi_selected.clear();
                    self.clamp_item_cursors();
                }
            }
            KeyCode::BackTab | KeyCode::Char('p' | 'P') => {
                if self.items.len() > 1 {
                    self.item_cursor = if self.item_cursor == 0 {
                        self.items.len() - 1
                    } else {
                        self.item_cursor - 1
                    };
                    self.item_option_cursor = 0;
                    self.item_multi_selected.clear();
                    self.clamp_item_cursors();
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if let Some((_, _, opt_len, _)) = open_q {
                    if opt_len > 0 {
                        self.item_option_cursor = self.item_option_cursor.saturating_sub(1);
                        return Vec::new();
                    }
                }
                self.item_cursor = self.item_cursor.saturating_sub(1);
                self.item_option_cursor = 0;
                self.item_multi_selected.clear();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if let Some((_, _, opt_len, _)) = open_q {
                    if opt_len > 0 {
                        self.item_option_cursor = (self.item_option_cursor + 1).min(opt_len - 1);
                        return Vec::new();
                    }
                }
                if self.item_cursor + 1 < self.items.len() {
                    self.item_cursor += 1;
                    self.item_option_cursor = 0;
                    self.item_multi_selected.clear();
                }
            }
            KeyCode::Char(ch @ '1'..='8') => {
                let idx1 = u32::from((ch as u8) - b'0');
                if let Some((item_id, qid, opt_len, multi)) = open_q {
                    if (idx1 as usize) <= opt_len {
                        if multi {
                            if let Some(pos) =
                                self.item_multi_selected.iter().position(|x| *x == idx1)
                            {
                                self.item_multi_selected.remove(pos);
                            } else {
                                self.item_multi_selected.push(idx1);
                                self.item_multi_selected.sort_unstable();
                            }
                            return Vec::new();
                        }
                        return vec![TuiAction::AnswerItemQuestion {
                            item_id,
                            question_id: qid,
                            selected_options: vec![idx1],
                            custom_text: None,
                        }];
                    }
                }
            }
            KeyCode::Char(' ') => {
                if let Some((_, _, opt_len, true)) = open_q {
                    let idx1 = (self.item_option_cursor + 1) as u32;
                    if (idx1 as usize) <= opt_len {
                        if let Some(pos) = self.item_multi_selected.iter().position(|x| *x == idx1)
                        {
                            self.item_multi_selected.remove(pos);
                        } else {
                            self.item_multi_selected.push(idx1);
                            self.item_multi_selected.sort_unstable();
                        }
                    }
                }
            }
            KeyCode::Enter => {
                if let Some((item_id, qid, opt_len, multi)) = open_q {
                    if opt_len > 0 {
                        let sel = if multi && !self.item_multi_selected.is_empty() {
                            self.item_multi_selected.clone()
                        } else {
                            vec![(self.item_option_cursor + 1).min(opt_len) as u32]
                        };
                        return vec![TuiAction::AnswerItemQuestion {
                            item_id,
                            question_id: qid,
                            selected_options: sel,
                            custom_text: None,
                        }];
                    }
                }
            }
            KeyCode::Char('r' | 'R') => {
                return vec![TuiAction::RefreshWave1];
            }
            _ => {}
        }
        Vec::new()
    }

    fn handle_tasks_view_key(&mut self, key: KeyEvent) -> Vec<TuiAction> {
        match key.code {
            KeyCode::Char('f' | 'F') => {
                self.task_filter = self.task_filter.next();
                self.tasks_view_idx = 0;
                self.confirm_cursor = 0;
                self.body_scroll = 0;
                self.clamp_confirm_cursor();
                self.set_notice(format!("Filter: {}", self.task_filter.label(self.lang)));
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.tasks_view_idx = self.tasks_view_idx.saturating_sub(1);
                self.confirm_cursor = 0;
                self.body_scroll = 0;
                self.clamp_confirm_cursor();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let len = self.filtered_tasks().len();
                if self.tasks_view_idx + 1 < len {
                    self.tasks_view_idx += 1;
                    self.confirm_cursor = 0;
                    self.body_scroll = 0;
                    self.clamp_confirm_cursor();
                }
            }
            KeyCode::Char(ch @ '1'..='3') => {
                let choice_index = usize::from((ch as u8) - b'1');
                if let Some((task_id, len)) = self.selected_confirm_target() {
                    if choice_index < len {
                        return vec![TuiAction::ConfirmTask {
                            task_id,
                            choice_index,
                        }];
                    }
                }
            }
            KeyCode::Char('x' | 'X') => {
                if let Some(task) = self.selected_task() {
                    if !task.state.is_terminal() {
                        return vec![TuiAction::CancelTask { task_id: task.id }];
                    }
                }
            }
            KeyCode::Char('r' | 'R') => {
                return vec![TuiAction::RefreshTasks];
            }
            _ => {}
        }
        Vec::new()
    }

    fn handle_skills_view_key(&mut self, key: KeyEvent) -> Vec<TuiAction> {
        let (pending_len, quar_len) = self
            .evolve_overview
            .as_ref()
            .map(|o| (o.skills.pending_confirm.len(), o.skills.quarantined.len()))
            .unwrap_or((0, 0));
        let total = pending_len + quar_len;
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.skill_cursor = self.skill_cursor.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if total > 0 {
                    self.skill_cursor = (self.skill_cursor + 1).min(total - 1);
                }
            }
            KeyCode::Char('a' | 'A') => {
                if let Some(card) = self
                    .evolve_overview
                    .as_ref()
                    .and_then(|o| o.skills.pending_confirm.get(self.skill_cursor))
                {
                    let sha = card
                        .inspection
                        .on_disk_sha256
                        .clone()
                        .unwrap_or_else(|| card.record.content_sha256.clone());
                    return vec![TuiAction::SkillDecision {
                        skill_name: card.record.name.clone(),
                        action: SkillHitlAction::Approve,
                        expected_sha256: sha,
                    }];
                }
            }
            KeyCode::Char('d' | 'D') => {
                if let Some(card) = self
                    .evolve_overview
                    .as_ref()
                    .and_then(|o| o.skills.pending_confirm.get(self.skill_cursor))
                {
                    let sha = card
                        .inspection
                        .on_disk_sha256
                        .clone()
                        .unwrap_or_else(|| card.record.content_sha256.clone());
                    return vec![TuiAction::SkillDecision {
                        skill_name: card.record.name.clone(),
                        action: SkillHitlAction::Reject,
                        expected_sha256: sha,
                    }];
                }
            }
            KeyCode::Char('u' | 'U') => {
                if let Some(ov) = self.evolve_overview.as_ref() {
                    let q_idx = self
                        .skill_cursor
                        .checked_sub(ov.skills.pending_confirm.len());
                    if let Some(card) = q_idx.and_then(|i| ov.skills.quarantined.get(i)) {
                        if let Some(ref batch_id) = card.record.quarantine_batch_id {
                            return vec![TuiAction::SkillRestore {
                                batch_id: batch_id.clone(),
                                expected_sha256: card.record.content_sha256.clone(),
                            }];
                        }
                    }
                }
            }
            KeyCode::Char('r' | 'R') => return vec![TuiAction::RefreshEvolve],
            _ => {}
        }
        Vec::new()
    }

    fn handle_ontology_view_key(&mut self, key: KeyEvent) -> Vec<TuiAction> {
        let snaps = self
            .evolve_overview
            .as_ref()
            .map(|o| o.ontology.drift.snapshots.as_slice())
            .unwrap_or(&[]);
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.ontology_cursor = self.ontology_cursor.saturating_sub(1);
                self.pending_rollback_version = None;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if !snaps.is_empty() {
                    self.ontology_cursor = (self.ontology_cursor + 1).min(snaps.len() - 1);
                    self.pending_rollback_version = None;
                }
            }
            // Two-step rollback: pressing 'r' ONLY arms `pending_rollback_version`; 'y' executes.
            KeyCode::Char('r' | 'R') => {
                if let Some(snap) = snaps.get(self.ontology_cursor) {
                    self.pending_rollback_version = Some(snap.version);
                    self.set_notice(format!(
                        "Confirm rollback to v{}? Press [y] to confirm or [n]/Esc to cancel.",
                        snap.version
                    ));
                } else {
                    return vec![TuiAction::RefreshEvolve];
                }
            }
            KeyCode::Char('y' | 'Y') => {
                if let Some(target_version) = self.pending_rollback_version.take() {
                    return vec![TuiAction::RollbackOntology { target_version }];
                }
            }
            KeyCode::Char('n' | 'N') => {
                if self.pending_rollback_version.take().is_some() {
                    self.set_notice("Ontology rollback cancelled");
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn handle_agents_view_key(&mut self, key: KeyEvent) -> Vec<TuiAction> {
        let agents = self
            .agents_snapshot
            .as_ref()
            .map(|s| s.agents.as_slice())
            .unwrap_or(&[]);
        let oauth_len = agents.len();
        let total_rows = oauth_len + self.api_providers.len();
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.agent_cursor = self.agent_cursor.saturating_sub(1);
                self.account_cursor = 0;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if total_rows > 0 {
                    self.agent_cursor = (self.agent_cursor + 1).min(total_rows - 1);
                    self.account_cursor = 0;
                }
            }
            KeyCode::Left | KeyCode::Char('h') => {
                if self.agent_cursor < oauth_len {
                    self.account_cursor = self.account_cursor.saturating_sub(1);
                }
            }
            KeyCode::Right | KeyCode::Char('l') => {
                if self.agent_cursor < oauth_len {
                    if let Some(ag) = agents.get(self.agent_cursor) {
                        if !ag.managed_accounts.is_empty() {
                            self.account_cursor =
                                (self.account_cursor + 1).min(ag.managed_accounts.len() - 1);
                        }
                    }
                }
            }
            KeyCode::Enter => {
                if self.agent_cursor < oauth_len {
                    if let Some(ag) = agents.get(self.agent_cursor) {
                        if let Some(acct) = ag.managed_accounts.get(self.account_cursor) {
                            return vec![TuiAction::SelectManagedAccount {
                                agent: ag.agent,
                                account: acct.id.clone(),
                            }];
                        }
                    }
                } else if let Some(ap) = self.api_providers.get(self.agent_cursor - oauth_len) {
                    if ap.available {
                        return vec![TuiAction::SelectProvider {
                            provider: ap.provider.clone(),
                            model: Some(ap.default_model.clone()),
                        }];
                    }
                    if ap.provider == "ollama" {
                        self.set_notice(
                            "Configure: jeo-bot provider set ollama --base-url http://127.0.0.1:11434",
                        );
                    } else {
                        self.set_notice(format!(
                            "Configure: jeo-bot provider set {} --api-key-stdin",
                            ap.provider
                        ));
                    }
                }
            }
            KeyCode::Char('r' | 'R') => return vec![TuiAction::ShowAgents { refresh: true }],
            KeyCode::Char('s' | 'S') => return vec![TuiAction::SyncRouter],
            KeyCode::Char('c' | 'C') => {
                if self.agent_cursor < oauth_len {
                    if let Some(ag) = agents.get(self.agent_cursor) {
                        // S-L6: Never dead-end on "System default" when clearing cooldown via `c`.
                        let account = ag
                            .managed_accounts
                            .get(self.account_cursor)
                            .filter(|m| m.id != "system")
                            .map(|m| m.id.clone())
                            .or_else(|| {
                                ag.managed_accounts
                                    .iter()
                                    .find(|m| m.id != "system" && m.in_cooldown)
                                    .map(|m| m.id.clone())
                            });
                        return vec![TuiAction::ClearAccountCooldown {
                            agent: ag.agent,
                            account,
                        }];
                    }
                }
            }
            _ => {}
        }
        Vec::new()
    }

    fn handle_cua_view_key(&mut self, key: KeyEvent) -> Vec<TuiAction> {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.cua_scroll = self.cua_scroll.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.cua_scroll = self.cua_scroll.saturating_add(1);
            }
            KeyCode::Char('r' | 'R') => return vec![TuiAction::RefreshEvolve],
            _ => {}
        }
        Vec::new()
    }

    fn handle_input_key(&mut self, key: KeyEvent, ctrl: bool, alt: bool) -> Vec<TuiAction> {
        match key.code {
            KeyCode::Up => {
                if self.input.is_empty() && self.selected_confirm_target().is_some() {
                    self.confirm_cursor = self.confirm_cursor.saturating_sub(1);
                }
            }
            KeyCode::Down => {
                if self.input.is_empty() {
                    if let Some((_, options_len)) = self.selected_confirm_target() {
                        self.confirm_cursor = (self.confirm_cursor + 1).min(options_len - 1);
                    }
                }
            }
            KeyCode::Left => {
                self.cursor_chars = self.cursor_chars.saturating_sub(1);
            }
            KeyCode::Right => {
                self.cursor_chars = (self.cursor_chars + 1).min(self.input_char_len());
            }
            KeyCode::Home => {
                self.cursor_chars = 0;
            }
            KeyCode::End => {
                self.cursor_chars = self.input_char_len();
            }
            KeyCode::Backspace => {
                self.delete_char_before();
            }
            KeyCode::Delete => {
                self.delete_char_at();
            }
            KeyCode::Enter => {
                return self.submit_input();
            }
            KeyCode::Char(ch) if !ctrl && !alt => {
                self.insert_char(ch);
            }
            _ => {}
        }
        Vec::new()
    }

    fn submit_input(&mut self) -> Vec<TuiAction> {
        let trimmed = self.input.trim().to_string();
        if trimmed.is_empty() {
            if let Some((task_id, options_len)) = self.selected_confirm_target() {
                let choice_index = self.confirm_cursor.min(options_len - 1);
                return vec![TuiAction::ConfirmTask {
                    task_id,
                    choice_index,
                }];
            }
            return Vec::new();
        }

        self.clear_input();
        if trimmed.starts_with('/') {
            self.parse_slash_command(&trimmed)
        } else if self.role == AgentRole::Coding {
            vec![TuiAction::SubmitCodingPrompt { prompt: trimmed }]
        } else {
            vec![TuiAction::SubmitPrompt { prompt: trimmed }]
        }
    }

    fn parse_slash_command(&mut self, line: &str) -> Vec<TuiAction> {
        let (cmd_raw, rest_raw) = match line.split_once(char::is_whitespace) {
            Some((cmd, rest)) => (cmd, rest.trim()),
            None => (line, ""),
        };
        let cmd = cmd_raw.to_ascii_lowercase();

        match cmd.as_str() {
            "/model" | "/mode" => {
                if rest_raw.is_empty() {
                    self.open_model_picker();
                    return Vec::new();
                }
                match parse_execution_mode(rest_raw) {
                    Ok(mode) => {
                        // Do not optimistically mutate `self.mode` before the caller validates
                        // the provider name so unknown providers can never make the status bar lie.
                        vec![TuiAction::SetMode(mode)]
                    }
                    Err(err) => {
                        if !rest_raw.contains(char::is_whitespace)
                            && jeo_bot_policy::validate_router_provider_name(rest_raw).is_ok()
                        {
                            vec![TuiAction::SelectProvider {
                                provider: rest_raw.to_string(),
                                model: None,
                            }]
                        } else {
                            self.set_notice(err);
                            Vec::new()
                        }
                    }
                }
            }
            "/provider" | "/providers" => {
                let parts: Vec<&str> = rest_raw.split_whitespace().collect();
                if parts.is_empty() || parts[0].eq_ignore_ascii_case("list") {
                    let mut actions = self.switch_view(TuiView::AgentsJev);
                    actions.push(TuiAction::ShowProviders { refresh: false });
                    actions
                } else if parts[0].eq_ignore_ascii_case("refresh")
                    || parts[0].eq_ignore_ascii_case("reload")
                {
                    vec![TuiAction::ShowProviders { refresh: true }]
                } else if parts[0].eq_ignore_ascii_case("select") && parts.len() >= 2 {
                    vec![TuiAction::SelectProvider {
                        provider: parts[1].to_string(),
                        model: parts.get(2).map(|s| (*s).to_string()),
                    }]
                } else if jeo_bot_policy::validate_router_provider_name(parts[0]).is_ok() {
                    vec![TuiAction::SelectProvider {
                        provider: parts[0].to_string(),
                        model: parts.get(1).map(|s| (*s).to_string()),
                    }]
                } else {
                    self.set_notice("Usage: /provider [list|refresh|select <provider> [model]]");
                    Vec::new()
                }
            }
            "/agents" => {
                let parts: Vec<&str> = rest_raw.split_whitespace().collect();
                if parts.is_empty() {
                    return vec![TuiAction::ShowAgents { refresh: false }];
                }
                let sub = parts[0].to_ascii_lowercase();
                if matches!(sub.as_str(), "refresh" | "reload" | "--refresh") && parts.len() == 1 {
                    return vec![TuiAction::ShowAgents { refresh: true }];
                }
                if sub == "capabilities" || sub == "caps" {
                    let Some(raw_agent) = parts.get(1) else {
                        self.set_notice("Usage: /agents capabilities <agent>");
                        return Vec::new();
                    };
                    return match jeo_bot_policy::validate_cli_agent_name(raw_agent) {
                        Ok(agent) => vec![TuiAction::ShowAgentCapabilities { agent }],
                        Err(e) => {
                            self.set_notice(e.to_string());
                            Vec::new()
                        }
                    };
                }
                if sub == "clear-cooldown" {
                    let Some(raw_agent) = parts.get(1) else {
                        self.set_notice("Usage: /agents clear-cooldown <agent> [account]");
                        return Vec::new();
                    };
                    return match jeo_bot_policy::validate_cli_agent_name(raw_agent) {
                        Ok(agent) => vec![TuiAction::ClearAccountCooldown {
                            agent,
                            account: parts.get(2).map(|s| (*s).to_string()),
                        }],
                        Err(e) => {
                            self.set_notice(e.to_string());
                            Vec::new()
                        }
                    };
                }
                self.set_notice("Usage: /agents [refresh|capabilities <agent>]");
                Vec::new()
            }
            "/jev" => {
                let parts: Vec<&str> = rest_raw.split_whitespace().collect();
                if parts.is_empty() || parts[0].eq_ignore_ascii_case("status") {
                    self.switch_view(TuiView::AgentsJev);
                    return vec![TuiAction::RefreshEvolve];
                }
                match parts[0].to_ascii_lowercase().as_str() {
                    "trace" => {
                        self.switch_view(TuiView::AgentsJev);
                        vec![TuiAction::ShowJevTrace]
                    }
                    "backend" => {
                        let Some(raw_backend) = parts.get(1) else {
                            self.set_notice("Usage: /jev backend <kind>");
                            return Vec::new();
                        };
                        match jeo_bot_types::JevBackendKind::from_str(raw_backend) {
                            Ok(backend) => vec![TuiAction::SetJevBackend { backend }],
                            Err(e) => {
                                self.set_notice(e);
                                Vec::new()
                            }
                        }
                    }
                    _ => {
                        self.set_notice("Usage: /jev [status|backend <kind>|trace]");
                        Vec::new()
                    }
                }
            }
            "/role" => {
                if rest_raw.is_empty() {
                    let next = match self.role {
                        AgentRole::Chat => AgentRole::Coding,
                        AgentRole::Coding => AgentRole::Chat,
                    };
                    self.role = next;
                    self.set_notice(format!("Role set to {}", next.as_str()));
                    return vec![TuiAction::SetRole(next)];
                }
                match AgentRole::from_str(rest_raw) {
                    Ok(role) => {
                        self.role = role;
                        self.set_notice(format!("Role set to {}", role.as_str()));
                        vec![TuiAction::SetRole(role)]
                    }
                    Err(err) => {
                        self.set_notice(err);
                        Vec::new()
                    }
                }
            }
            "/code" => {
                if rest_raw.is_empty() {
                    self.set_notice("Usage: /code <prompt>");
                    return Vec::new();
                }
                vec![TuiAction::SubmitCodingPrompt {
                    prompt: rest_raw.to_string(),
                }]
            }
            "/profile" => {
                if rest_raw.is_empty() {
                    self.open_model_picker();
                    return Vec::new();
                }
                match RouterProfile::from_str(rest_raw) {
                    Ok(profile) => {
                        let mode = ExecutionMode::Router { profile };
                        self.mode = mode.clone();
                        self.set_notice(format!("Mode set to {mode}"));
                        vec![TuiAction::SetMode(mode)]
                    }
                    Err(_) => {
                        self.set_notice(
                            "invalid router profile (expected: default, fast, coding, reasoning, cheap, local)",
                        );
                        Vec::new()
                    }
                }
            }
            "/thinking" => {
                if rest_raw.is_empty() {
                    self.open_thinking_picker();
                    return Vec::new();
                }
                match ThinkingLevel::from_str(rest_raw) {
                    Ok(lvl) => {
                        self.thinking = lvl;
                        self.thinking_source = "session".to_string();
                        self.set_notice(format!("Thinking set to {lvl} (session)"));
                        vec![TuiAction::SetThinking(lvl)]
                    }
                    Err(err) => {
                        self.set_notice(err);
                        Vec::new()
                    }
                }
            }
            "/tasks" => {
                self.set_notice("Refreshing tasks...");
                vec![TuiAction::RefreshTasks]
            }
            "/status" => vec![TuiAction::ShowStatus],
            "/confirm" => {
                let mut parts = rest_raw.split_whitespace();
                let (Some(id_raw), Some(choice_raw), None) =
                    (parts.next(), parts.next(), parts.next())
                else {
                    self.set_notice("Usage: /confirm <id> <n>");
                    return Vec::new();
                };
                let Ok(task_id) = id_raw.strip_prefix('#').unwrap_or(id_raw).parse::<u64>() else {
                    self.set_notice("Invalid task id in /confirm <id> <n>");
                    return Vec::new();
                };
                let Ok(choice_1based) = choice_raw.parse::<usize>() else {
                    self.set_notice("Invalid option number in /confirm <id> <n>");
                    return Vec::new();
                };
                let Some(task) = self.tasks.iter().find(|t| t.id == task_id) else {
                    self.set_notice(format!("Unknown task #{task_id}; confirmation rejected"));
                    return Vec::new();
                };
                if task.state != TaskState::NeedsConfirm {
                    self.set_notice(format!("Task #{task_id} is not awaiting confirmation"));
                    return Vec::new();
                }
                let opt_len = task.confirm_options.len();
                if choice_1based == 0 || choice_1based > opt_len {
                    self.set_notice(format!(
                        "Invalid option {choice_1based} for task #{task_id} (expected 1..={opt_len})"
                    ));
                    return Vec::new();
                }
                vec![TuiAction::ConfirmTask {
                    task_id,
                    choice_index: choice_1based - 1,
                }]
            }
            "/cancel" => {
                let Some(id_raw) = rest_raw.split_whitespace().next() else {
                    self.set_notice("Usage: /cancel <id>");
                    return Vec::new();
                };
                if rest_raw.split_whitespace().count() > 1 {
                    self.set_notice("Usage: /cancel <id>");
                    return Vec::new();
                }
                let Ok(task_id) = id_raw.strip_prefix('#').unwrap_or(id_raw).parse::<u64>() else {
                    self.set_notice("Invalid task id in /cancel <id>");
                    return Vec::new();
                };
                let Some(task) = self.tasks.iter().find(|t| t.id == task_id) else {
                    self.set_notice(format!("Unknown task #{task_id}"));
                    return Vec::new();
                };
                if task.state.is_terminal() {
                    self.set_notice(format!("Task #{task_id} is already {}", task.state));
                    return Vec::new();
                }
                vec![TuiAction::CancelTask { task_id }]
            }
            "/followup" => {
                let Some((id_raw, prompt_raw)) = rest_raw.split_once(char::is_whitespace) else {
                    self.set_notice("Usage: /followup <id> <prompt>");
                    return Vec::new();
                };
                let Ok(task_id) = id_raw.strip_prefix('#').unwrap_or(id_raw).parse::<u64>() else {
                    self.set_notice("Invalid task id in /followup <id> <prompt>");
                    return Vec::new();
                };
                let prompt = prompt_raw.trim();
                if prompt.is_empty() {
                    self.set_notice("Usage: /followup <id> <prompt>");
                    return Vec::new();
                }
                vec![TuiAction::FollowUp {
                    task_id,
                    prompt: prompt.to_string(),
                }]
            }
            "/new" => {
                self.set_notice("Started fresh conversation context");
                vec![TuiAction::NewConversation]
            }
            "/bot" => {
                if rest_raw.is_empty() {
                    vec![TuiAction::SwitchBot(None)]
                } else {
                    vec![TuiAction::SwitchBot(Some(rest_raw.to_string()))]
                }
            }
            "/view" => {
                if rest_raw.is_empty() {
                    self.set_notice("Usage: /view <1..6|chat|tasks|skills|ontology|agents|cua>");
                    return Vec::new();
                }
                match TuiView::from_str(rest_raw) {
                    Ok(v) => self.switch_view(v),
                    Err(err) => {
                        self.set_notice(err);
                        Vec::new()
                    }
                }
            }
            "/lang" => {
                if rest_raw.is_empty() {
                    self.lang = if self.lang == TuiLang::En {
                        TuiLang::Ko
                    } else {
                        TuiLang::En
                    };
                    self.set_notice(if self.lang == TuiLang::Ko {
                        "언어: 한국어 (ko)"
                    } else {
                        "Language: English (en)"
                    });
                    return Vec::new();
                }
                match TuiLang::from_str(rest_raw) {
                    Ok(l) => {
                        self.lang = l;
                        self.set_notice(if l == TuiLang::Ko {
                            "언어: 한국어 (ko)"
                        } else {
                            "Language: English (en)"
                        });
                    }
                    Err(err) => self.set_notice(err),
                }
                Vec::new()
            }
            "/workspace" => {
                if rest_raw.is_empty() {
                    self.set_notice("Usage: /workspace <dir>");
                    Vec::new()
                } else {
                    vec![TuiAction::SetWorkspace(rest_raw.to_string())]
                }
            }
            "/dry-run" => {
                if rest_raw.eq_ignore_ascii_case("on") && !self.dry_run
                    || rest_raw.eq_ignore_ascii_case("off") && self.dry_run
                    || rest_raw.is_empty()
                {
                    vec![TuiAction::ToggleDryRun]
                } else {
                    self.set_notice(format!(
                        "dry-run is {}",
                        if self.dry_run { "on" } else { "off" }
                    ));
                    Vec::new()
                }
            }
            "/account" => {
                let parts: Vec<&str> = rest_raw.split_whitespace().collect();
                if parts.is_empty() || parts[0].eq_ignore_ascii_case("list") {
                    self.switch_view(TuiView::AgentsJev)
                } else if parts[0].eq_ignore_ascii_case("select") && parts.len() >= 3 {
                    match CliAgentKind::from_str(parts[1]) {
                        Ok(agent) => vec![TuiAction::SelectManagedAccount {
                            agent,
                            account: parts[2..].join(" "),
                        }],
                        Err(e) => {
                            self.set_notice(e);
                            Vec::new()
                        }
                    }
                } else {
                    self.set_notice("Usage: /account [list|select <agent> <id|label|system>]");
                    Vec::new()
                }
            }
            "/skill" => {
                let parts: Vec<&str> = rest_raw.split_whitespace().collect();
                if parts.is_empty() {
                    return self.switch_view(TuiView::Skills);
                }
                if parts.len() < 2 {
                    self.set_notice("Usage: /skill <approve|reject|restore> <name>");
                    return Vec::new();
                }
                let verb = parts[0].to_ascii_lowercase();
                let name = parts[1];
                let Some(ov) = self.evolve_overview.as_ref() else {
                    self.set_notice("Skills overview not loaded yet; refreshing");
                    return vec![TuiAction::RefreshEvolve];
                };
                match verb.as_str() {
                    "approve" | "reject" => {
                        let action = if verb == "approve" {
                            SkillHitlAction::Approve
                        } else {
                            SkillHitlAction::Reject
                        };
                        if let Some(card) = ov
                            .skills
                            .pending_confirm
                            .iter()
                            .find(|c| c.record.name == name)
                        {
                            let sha = card
                                .inspection
                                .on_disk_sha256
                                .clone()
                                .unwrap_or_else(|| card.record.content_sha256.clone());
                            vec![TuiAction::SkillDecision {
                                skill_name: card.record.name.clone(),
                                action,
                                expected_sha256: sha,
                            }]
                        } else {
                            self.set_notice(format!("Pending skill '{name}' not found"));
                            Vec::new()
                        }
                    }
                    "restore" => {
                        if let Some(card) =
                            ov.skills.quarantined.iter().find(|c| c.record.name == name)
                        {
                            if let Some(ref batch_id) = card.record.quarantine_batch_id {
                                vec![TuiAction::SkillRestore {
                                    batch_id: batch_id.clone(),
                                    expected_sha256: card.record.content_sha256.clone(),
                                }]
                            } else {
                                self.set_notice("Quarantined skill missing batch id");
                                Vec::new()
                            }
                        } else {
                            self.set_notice(format!("Quarantined skill '{name}' not found"));
                            Vec::new()
                        }
                    }
                    _ => {
                        self.set_notice("Usage: /skill <approve|reject|restore> <name>");
                        Vec::new()
                    }
                }
            }
            "/ontology" => {
                let parts: Vec<&str> = rest_raw.split_whitespace().collect();
                if parts.is_empty() {
                    return self.switch_view(TuiView::Ontology);
                }
                match parts[0].to_ascii_lowercase().as_str() {
                    "rollback" if parts.len() == 2 => {
                        if let Ok(ver) = parts[1]
                            .strip_prefix('v')
                            .unwrap_or(parts[1])
                            .parse::<i64>()
                        {
                            self.pending_rollback_version = Some(ver);
                            self.set_notice(format!(
                                "Rollback to v{ver} armed — type /ontology confirm (or press y) to execute"
                            ));
                        } else {
                            self.set_notice("Invalid ontology version number");
                        }
                        Vec::new()
                    }
                    "confirm" => {
                        if let Some(target_version) = self.pending_rollback_version.take() {
                            vec![TuiAction::RollbackOntology { target_version }]
                        } else {
                            self.set_notice(
                                "No rollback armed; run /ontology rollback <ver> first",
                            );
                            Vec::new()
                        }
                    }
                    "cancel" => {
                        self.pending_rollback_version = None;
                        self.set_notice("Ontology rollback cancelled");
                        Vec::new()
                    }
                    _ => {
                        self.set_notice("Usage: /ontology <rollback <ver>|confirm|cancel>");
                        Vec::new()
                    }
                }
            }
            "/sync" => vec![TuiAction::SyncRouter],
            "/cua" => self.switch_view(TuiView::Cua),
            "/items" | "/item" => self.switch_view(TuiView::Items),
            "/worktree" | "/workers" => self.switch_view(TuiView::Orch),
            "/auto" => self.switch_view(TuiView::Automations),
            "/session" | "/sessions" => self.switch_view(TuiView::Sessions),
            "/plugin" | "/plugins" => self.switch_view(TuiView::Plugins),
            "/tools" | "/skills" => self.switch_view(TuiView::ToolsSkills),
            "/connectors" | "/connector" => self.switch_view(TuiView::Connectors),
            "/webhooks" | "/webhook" => self.switch_view(TuiView::Webhooks),
            "/suggestions" | "/look-around" => self.switch_view(TuiView::Suggestions),
            "/tidy-up" | "/chats" | "/new-chat" | "/visual" => {
                self.switch_view(TuiView::MemoryChats)
            }
            "/set-provider" => {
                let mut parts = rest_raw.split_whitespace();
                if let Some(p) = parts.next() {
                    let m = parts.next().map(str::to_string);
                    vec![TuiAction::SetBotProviderQuick {
                        provider: p.to_string(),
                        model: m,
                    }]
                } else {
                    self.switch_view(TuiView::ToolsSkills)
                }
            }
            "/mail" => {
                if rest_raw.trim().is_empty() {
                    self.switch_view(TuiView::Orch)
                } else {
                    let mut parts = rest_raw.splitn(2, ' ');
                    let to = parts.next().unwrap_or("@all").to_string();
                    let body = parts.next().unwrap_or("").to_string();
                    vec![TuiAction::MailSendQuick {
                        to,
                        subject: "TUI message".to_string(),
                        body,
                    }]
                }
            }
            "/watch-pr" => {
                let pr = rest_raw.trim();
                if pr.is_empty() {
                    self.set_notice("Usage: /watch-pr <owner/repo#n>");
                    Vec::new()
                } else {
                    vec![TuiAction::WatchPrQuick {
                        pr_ref: pr.to_string(),
                    }]
                }
            }
            "/help" => vec![TuiAction::ShowHelp],
            "/quit" | "/exit" => {
                self.should_quit = true;
                vec![TuiAction::Quit]
            }
            _ => {
                self.set_notice("Unknown command — type /help for commands");
                Vec::new()
            }
        }
    }

    fn upsert_task(&mut self, record: TaskRecord) {
        let prev_selected_id = self.tasks.get(self.selected_task_idx).map(|t| t.id);
        let prev_filtered_id = self.filtered_tasks().get(self.tasks_view_idx).map(|t| t.id);
        if let Some(pos) = self.tasks.iter().position(|t| t.id == record.id) {
            self.tasks[pos] = record;
            let flen = self.filtered_tasks().len();
            if let Some(fid) = prev_filtered_id {
                if let Some(new_fidx) = self.filtered_tasks().iter().position(|t| t.id == fid) {
                    self.tasks_view_idx = new_fidx;
                } else {
                    self.tasks_view_idx = self.tasks_view_idx.min(flen.saturating_sub(1));
                }
            } else {
                self.tasks_view_idx = self.tasks_view_idx.min(flen.saturating_sub(1));
            }
            return;
        }

        // Insert newest tasks at the top while keeping the user's current selection pinned.
        self.tasks.insert(0, record);
        if let Some(prev_id) = prev_selected_id {
            if let Some(new_idx) = self.tasks.iter().position(|t| t.id == prev_id) {
                self.selected_task_idx = new_idx;
            }
        } else {
            self.selected_task_idx = 0;
        }
        if let Some(fid) = prev_filtered_id {
            if let Some(new_fidx) = self.filtered_tasks().iter().position(|t| t.id == fid) {
                self.tasks_view_idx = new_fidx;
            } else {
                self.tasks_view_idx = 0;
            }
        } else {
            self.tasks_view_idx = 0;
        }
    }

    fn selected_confirm_target(&self) -> Option<(u64, usize)> {
        let task = self.selected_task()?;
        if task.state == TaskState::NeedsConfirm && !task.confirm_options.is_empty() {
            Some((task.id, task.confirm_options.len()))
        } else {
            None
        }
    }

    fn clamp_selected_task(&mut self) {
        if self.tasks.is_empty() {
            self.selected_task_idx = 0;
        } else {
            self.selected_task_idx = self.selected_task_idx.min(self.tasks.len() - 1);
        }
    }

    fn clamp_confirm_cursor(&mut self) {
        match self.selected_confirm_target() {
            Some((_, len)) => {
                self.confirm_cursor = self.confirm_cursor.min(len - 1);
            }
            None => {
                self.confirm_cursor = 0;
            }
        }
    }

    pub fn set_notice(&mut self, msg: impl Into<String>) {
        self.notice = Some(single_line(&msg.into()));
    }

    fn input_char_len(&self) -> usize {
        self.input.chars().count()
    }

    fn insert_char(&mut self, ch: char) {
        let len = self.input_char_len();
        if self.cursor_chars > len {
            self.cursor_chars = len;
        }
        let byte_idx = char_to_byte_idx(&self.input, self.cursor_chars);
        self.input.insert(byte_idx, ch);
        self.cursor_chars += 1;
    }

    fn delete_char_before(&mut self) {
        if self.cursor_chars == 0 {
            return;
        }
        let len = self.input_char_len();
        if self.cursor_chars > len {
            self.cursor_chars = len;
        }
        let start = char_to_byte_idx(&self.input, self.cursor_chars - 1);
        let end = char_to_byte_idx(&self.input, self.cursor_chars);
        self.input.drain(start..end);
        self.cursor_chars -= 1;
    }

    fn delete_char_at(&mut self) {
        let len = self.input_char_len();
        if self.cursor_chars >= len {
            return;
        }
        let start = char_to_byte_idx(&self.input, self.cursor_chars);
        let end = char_to_byte_idx(&self.input, self.cursor_chars + 1);
        self.input.drain(start..end);
    }

    fn clear_input(&mut self) {
        self.input.clear();
        self.cursor_chars = 0;
    }
}

pub fn agent_picker_items_from_snapshot(snap: &LoginRouterSnapshot) -> Vec<ModelPickerItem> {
    let mut items = Vec::new();
    for st in &snap.agents {
        if !st.logged_in {
            continue;
        }
        for model in &st.models {
            if !model.available {
                continue;
            }
            items.push(ModelPickerItem {
                label: format!("agent:{}/{}", st.agent.as_str(), model.id),
                detail: format!("[OAuth] {} [{}]", st.agent.as_str(), model.source.as_str()),
                mode: ExecutionMode::agent(st.agent, Some(model.id.clone())),
            });
        }
    }
    items
}

pub fn build_picker_items_unified(
    router_cfg: Option<&RouterConfig>,
    snap: Option<&LoginRouterSnapshot>,
    api_providers: &[ApiProviderStatus],
) -> Vec<ModelPickerItem> {
    let mut items = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    if let Some(s) = snap {
        for it in agent_picker_items_from_snapshot(s) {
            if seen.insert(it.label.clone()) {
                items.push(it);
            }
        }
    }
    for p in api_providers {
        if !p.available {
            continue;
        }
        let tag = if p.kind == "local" {
            "[Local]"
        } else {
            "[API]"
        };
        for m in &p.models {
            let label = format!("pinned:{}/{m}", p.provider);
            if seen.insert(label.clone()) {
                let is_def = m == &p.default_model;
                items.push(ModelPickerItem {
                    label,
                    detail: format!("{tag} {}{}", p.auth_source, if is_def { " *" } else { "" }),
                    mode: ExecutionMode::pinned(p.provider.clone(), Some(m.clone())),
                });
            }
        }
    }
    if let Some(cfg) = router_cfg {
        for r in &cfg.routes {
            if !r.enabled
                || jeo_bot_types::CliAgentKind::from_provider_name(&r.provider).is_some()
                || r.provider.eq_ignore_ascii_case("router")
            {
                continue;
            }
            let label = format!("pinned:{}/{}", r.provider, r.model);
            if seen.insert(label.clone()) {
                let tag = if r.provider == "ollama" {
                    "[Local]"
                } else {
                    "[API]"
                };
                items.push(ModelPickerItem {
                    label,
                    detail: format!("{tag} cost:{} prio:{}", r.cost_tier.as_str(), r.priority),
                    mode: ExecutionMode::pinned(r.provider.clone(), Some(r.model.clone())),
                });
            }
        }
    }
    items
}

pub(crate) fn router_profile_detail(profile: RouterProfile) -> &'static str {
    match profile {
        RouterProfile::Default => "Balanced auto routing across configured routes",
        RouterProfile::Fast => "Low-latency route for quick replies",
        RouterProfile::Coding => "Best route for code generation and edits",
        RouterProfile::Reasoning => "Deep reasoning route for complex analysis",
        RouterProfile::Cheap => "Lowest-cost route within policy",
        RouterProfile::Local => "Local-only model route",
    }
}

pub(crate) fn thinking_level_detail(level: ThinkingLevel) -> &'static str {
    match level {
        ThinkingLevel::Auto => "Follow router/task heuristic",
        ThinkingLevel::Off => "Disable extended thinking",
        ThinkingLevel::Low => "Light, fast reasoning budget",
        ThinkingLevel::Medium => "Balanced reasoning budget",
        ThinkingLevel::High => "Deep reasoning budget",
        ThinkingLevel::Max => "Maximum reasoning budget",
    }
}

fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map_or(s.len(), |(byte_idx, _)| byte_idx)
}

fn single_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}
