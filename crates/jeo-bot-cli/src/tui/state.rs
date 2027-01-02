use super::render::first_line;
use super::words::{state_word, step_word};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use jeo_bot_bots::{EvolveOverview, SkillHitlAction};
use jeo_bot_types::{
    api_provider_default_base_url, api_provider_default_model, api_provider_display_name,
    is_local_api_provider, parse_execution_mode, provider_supports_api_key,
    provider_supports_keyless_local, AgentRole, ApiAuthSource, ApiProviderStatus, CliAgentKind,
    ExecutionMode, LoginRouterSnapshot, RouterConfig, RouterProfile, TaskActivityEvent, TaskCounts,
    TaskEventRecord, TaskRecord, TaskState, ThinkingLevel, API_PROVIDER_NAMES,
};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::time::{Duration, Instant};

const MAX_EVENTS_PER_TASK: usize = 200;
/// For so long a card that came to the screen by itself takes no answer from the keyboard. An
/// Enter that was meant for something else, such as an empty line in a pasted text, may follow.
pub(super) const CARD_REST: Duration = Duration::from_millis(700);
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
        args: "[refresh]",
        summary: "Show logged-in CLI agents and sync model picker",
    },
    SlashCommandSpec {
        name: "/login",
        args: "[provider]",
        summary: "Login to OAuth agent or configure API/local provider",
    },
    SlashCommandSpec {
        name: "/api",
        args: "[provider]",
        summary: "Configure API & local provider keys, endpoints, and models",
    },
    SlashCommandSpec {
        name: "/logout",
        args: "<agent|provider>",
        summary: "Log out OAuth agent or remove API provider credentials",
    },
    SlashCommandSpec {
        name: "/provider",
        args: "[list|refresh|config <p>|set <p> ...|unset <p>|test <p>|select <p> [m]]",
        summary: "Inspect, configure, test, or switch OAuth & API/local providers",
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
        name: "/team",
        args: "[approve|cancel|<part> done|retry|stop]",
        summary: "Show the open team runs, or answer them",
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
        args: "<1..6|chat|activity|skills|memory|accounts|screen>",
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
        summary: "List or switch JeoBts managed CLI accounts",
    },
    SlashCommandSpec {
        name: "/skill",
        args: "<approve|reject|restore> <name>",
        summary: "Approve, reject, or restore a skill",
    },
    SlashCommandSpec {
        name: "/ontology",
        args: "<rollback <ver>|confirm|cancel>",
        summary: "Take the memory back to a saved state, in two steps",
    },
    SlashCommandSpec {
        name: "/sync",
        args: "",
        summary: "Sync logged-in CLI agents into router.json",
    },
    SlashCommandSpec {
        name: "/cua",
        args: "",
        summary: "Open the page Screen control",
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
pub enum LoginTargetKind {
    OAuth(CliAgentKind),
    ApiLocal(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginMenuItem {
    pub kind: LoginTargetKind,
    pub id: String,
    pub display_name: String,
    pub badge: String,
    pub status_text: String,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderConfigField {
    AuthSource,
    ApiKey,
    ApiKeyEnv,
    BaseUrl,
    DefaultModel,
    SyncRouter,
    Actions,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ProviderConfigModal {
    pub provider: String,
    pub display_name: String,
    pub supports_api_key: bool,
    pub supports_keyless_local: bool,
    pub has_stored_key: bool,
    pub auth_source: ApiAuthSource,
    pub api_key_buf: String,
    pub api_key_env: String,
    pub base_url: String,
    pub default_base_url: String,
    pub default_model: String,
    pub sync_router: bool,
    pub focused_field: usize,
    pub action_cursor: usize,
    pub error_msg: Option<String>,
}

impl fmt::Debug for ProviderConfigModal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key_repr = if self.api_key_buf.is_empty() {
            ""
        } else {
            "[REDACTED]"
        };
        f.debug_struct("ProviderConfigModal")
            .field("provider", &self.provider)
            .field("display_name", &self.display_name)
            .field("supports_api_key", &self.supports_api_key)
            .field("supports_keyless_local", &self.supports_keyless_local)
            .field("has_stored_key", &self.has_stored_key)
            .field("auth_source", &self.auth_source)
            .field("api_key_buf", &key_repr)
            .field("api_key_env", &self.api_key_env)
            .field("base_url", &self.base_url)
            .field("default_base_url", &self.default_base_url)
            .field("default_model", &self.default_model)
            .field("sync_router", &self.sync_router)
            .field("focused_field", &self.focused_field)
            .field("action_cursor", &self.action_cursor)
            .field("error_msg", &self.error_msg)
            .finish()
    }
}

impl ProviderConfigModal {
    pub fn allowed_auth_sources(&self) -> Vec<ApiAuthSource> {
        if !self.supports_api_key {
            vec![ApiAuthSource::Local]
        } else if self.supports_keyless_local {
            vec![
                ApiAuthSource::Local,
                ApiAuthSource::StoredKey,
                ApiAuthSource::EnvVar,
            ]
        } else {
            vec![ApiAuthSource::StoredKey, ApiAuthSource::EnvVar]
        }
    }

    pub fn fields(&self) -> Vec<ProviderConfigField> {
        let mut fields = vec![ProviderConfigField::AuthSource];
        match self.auth_source {
            ApiAuthSource::StoredKey if self.supports_api_key => {
                fields.push(ProviderConfigField::ApiKey);
            }
            ApiAuthSource::EnvVar if self.supports_api_key => {
                fields.push(ProviderConfigField::ApiKeyEnv);
            }
            _ => {}
        }
        fields.push(ProviderConfigField::BaseUrl);
        fields.push(ProviderConfigField::DefaultModel);
        fields.push(ProviderConfigField::SyncRouter);
        fields.push(ProviderConfigField::Actions);
        fields
    }

    pub fn cycle_auth_source(&mut self, dir: isize) {
        let allowed = self.allowed_auth_sources();
        if allowed.len() <= 1 {
            return;
        }
        let cur = allowed
            .iter()
            .position(|s| *s == self.auth_source)
            .unwrap_or(0) as isize;
        let next = (cur + dir).rem_euclid(allowed.len() as isize) as usize;
        self.auth_source = allowed[next];
        if self.auth_source != ApiAuthSource::StoredKey {
            self.api_key_buf.clear();
        }
        let len = self.fields().len();
        self.focused_field = self.focused_field.min(len.saturating_sub(1));
    }

    pub fn clear_secret(&mut self) {
        self.api_key_buf.clear();
    }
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
    LoginMenu {
        items: Vec<LoginMenuItem>,
        selected: usize,
    },
    ProviderConfig(ProviderConfigModal),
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
}

impl TuiView {
    pub const ALL: [Self; 6] = [
        Self::Chat,
        Self::Tasks,
        Self::Skills,
        Self::Ontology,
        Self::AgentsJev,
        Self::Cua,
    ];

    pub const fn index(self) -> u8 {
        match self {
            Self::Chat => 1,
            Self::Tasks => 2,
            Self::Skills => 3,
            Self::Ontology => 4,
            Self::AgentsJev => 5,
            Self::Cua => 6,
        }
    }

    /// The name of the page, as on the web page.
    pub const fn title(self, lang: TuiLang) -> &'static str {
        match (self, lang) {
            (Self::Chat, TuiLang::En) => "Chat",
            (Self::Tasks, TuiLang::En) => "Activity",
            (Self::Skills, TuiLang::En) => "Skills",
            (Self::Ontology, TuiLang::En) => "Memory",
            (Self::AgentsJev, TuiLang::En) => "AI accounts",
            (Self::Cua, TuiLang::En) => "Screen control",
            (Self::Chat, TuiLang::Ko) => "대화",
            (Self::Tasks, TuiLang::Ko) => "활동",
            (Self::Skills, TuiLang::Ko) => "스킬",
            (Self::Ontology, TuiLang::Ko) => "기억",
            (Self::AgentsJev, TuiLang::Ko) => "AI 계정",
            (Self::Cua, TuiLang::Ko) => "화면 조작",
        }
    }

    /// The same where the full names have no room.
    pub const fn short_title(self, lang: TuiLang) -> &'static str {
        match (self, lang) {
            (Self::Cua, TuiLang::En) => "Screen",
            (Self::Cua, TuiLang::Ko) => "화면",
            _ => self.title(lang),
        }
    }
}

impl FromStr for TuiView {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "1" | "chat" | "code" | "coding" => Ok(Self::Chat),
            "2" | "activity" | "tasks" | "task" | "inbox" | "queue" => Ok(Self::Tasks),
            "3" | "skills" | "skill" | "hitl" => Ok(Self::Skills),
            "4" | "memory" | "ontology" | "kg" | "knowledge" => Ok(Self::Ontology),
            "5" | "ai" | "agents" | "agent" | "accounts" | "account" | "jev" | "router" => {
                Ok(Self::AgentsJev)
            }
            "6" | "screen" | "cua" | "browser" => Ok(Self::Cua),
            _ => Err(
                "invalid view (expected: 1..6, chat, activity, skills, memory, accounts, screen)"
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

impl TuiLang {
    /// The words of this language.
    pub fn pick<T>(self, en: T, ko: T) -> T {
        match self {
            Self::En => en,
            Self::Ko => ko,
        }
    }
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
            (Self::NeedsConfirm, TuiLang::En) => "Waits for you",
            (Self::Running, TuiLang::En) => "Working",
            (Self::Done, TuiLang::En) => "Done",
            (Self::All, TuiLang::Ko) => "전체",
            (Self::NeedsConfirm, TuiLang::Ko) => "확인할 일",
            (Self::Running, TuiLang::Ko) => "작업 중",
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

#[derive(Clone, PartialEq, Eq)]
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
    SteerTask {
        task_id: u64,
        command: jeo_bot_bots::SteerCommand,
    },
    /// `/team` and what follows it.
    Team {
        arg: String,
    },
    SetMode(ExecutionMode),
    SetRole(AgentRole),
    SetThinking(ThinkingLevel),
    ShowAgents {
        refresh: bool,
    },
    ShowProviders {
        refresh: bool,
    },
    SelectProvider {
        provider: String,
        model: Option<String>,
    },
    LoginAgent {
        agent: CliAgentKind,
        device_auth: bool,
    },
    LogoutAgent {
        agent: CliAgentKind,
    },
    ConfigureProvider {
        provider: String,
        model: Option<String>,
        auth_source: Option<ApiAuthSource>,
        api_key: Option<String>,
        api_key_env: Option<String>,
        base_url: Option<String>,
        sync_router: bool,
    },
    UnsetProvider {
        provider: String,
        sync_router: bool,
    },
    TestProvider {
        provider: String,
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
    SyncExternal,
    ShowStatus,
    ShowHelp,
    Quit,
}

impl fmt::Debug for TuiAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SubmitPrompt { prompt } => f
                .debug_struct("SubmitPrompt")
                .field("prompt", prompt)
                .finish(),
            Self::SubmitCodingPrompt { prompt } => f
                .debug_struct("SubmitCodingPrompt")
                .field("prompt", prompt)
                .finish(),
            Self::FollowUp { task_id, prompt } => f
                .debug_struct("FollowUp")
                .field("task_id", task_id)
                .field("prompt", prompt)
                .finish(),
            Self::ConfirmTask {
                task_id,
                choice_index,
            } => f
                .debug_struct("ConfirmTask")
                .field("task_id", task_id)
                .field("choice_index", choice_index)
                .finish(),
            Self::CancelTask { task_id } => f
                .debug_struct("CancelTask")
                .field("task_id", task_id)
                .finish(),
            Self::SteerTask { task_id, command } => f
                .debug_struct("SteerTask")
                .field("task_id", task_id)
                .field("action", &command.action_name())
                .finish(),
            Self::Team { arg } => f.debug_struct("Team").field("arg", arg).finish(),
            Self::SetMode(m) => f.debug_tuple("SetMode").field(m).finish(),
            Self::SetRole(r) => f.debug_tuple("SetRole").field(r).finish(),
            Self::SetThinking(t) => f.debug_tuple("SetThinking").field(t).finish(),
            Self::ShowAgents { refresh } => f
                .debug_struct("ShowAgents")
                .field("refresh", refresh)
                .finish(),
            Self::ShowProviders { refresh } => f
                .debug_struct("ShowProviders")
                .field("refresh", refresh)
                .finish(),
            Self::SelectProvider { provider, model } => f
                .debug_struct("SelectProvider")
                .field("provider", provider)
                .field("model", model)
                .finish(),
            Self::LoginAgent { agent, device_auth } => f
                .debug_struct("LoginAgent")
                .field("agent", agent)
                .field("device_auth", device_auth)
                .finish(),
            Self::LogoutAgent { agent } => {
                f.debug_struct("LogoutAgent").field("agent", agent).finish()
            }
            Self::ConfigureProvider {
                provider,
                model,
                auth_source,
                api_key,
                api_key_env,
                base_url,
                sync_router,
            } => f
                .debug_struct("ConfigureProvider")
                .field("provider", provider)
                .field("model", model)
                .field("auth_source", auth_source)
                .field(
                    "api_key",
                    &if api_key.is_some() {
                        "[REDACTED]"
                    } else {
                        "None"
                    },
                )
                .field("api_key_env", api_key_env)
                .field("base_url", base_url)
                .field("sync_router", sync_router)
                .finish(),
            Self::UnsetProvider {
                provider,
                sync_router,
            } => f
                .debug_struct("UnsetProvider")
                .field("provider", provider)
                .field("sync_router", sync_router)
                .finish(),
            Self::TestProvider { provider } => f
                .debug_struct("TestProvider")
                .field("provider", provider)
                .finish(),
            Self::SwitchBot(s) => f.debug_tuple("SwitchBot").field(s).finish(),
            Self::NewConversation => f.write_str("NewConversation"),
            Self::RefreshTasks => f.write_str("RefreshTasks"),
            Self::RefreshEvolve => f.write_str("RefreshEvolve"),
            Self::ToggleDryRun => f.write_str("ToggleDryRun"),
            Self::SetWorkspace(w) => f.debug_tuple("SetWorkspace").field(w).finish(),
            Self::SelectManagedAccount { agent, account } => f
                .debug_struct("SelectManagedAccount")
                .field("agent", agent)
                .field("account", account)
                .finish(),
            Self::SyncRouter => f.write_str("SyncRouter"),
            Self::SkillDecision {
                skill_name,
                action,
                expected_sha256,
            } => f
                .debug_struct("SkillDecision")
                .field("skill_name", skill_name)
                .field("action", action)
                .field("expected_sha256", expected_sha256)
                .finish(),
            Self::SkillRestore {
                batch_id,
                expected_sha256,
            } => f
                .debug_struct("SkillRestore")
                .field("batch_id", batch_id)
                .field("expected_sha256", expected_sha256)
                .finish(),
            Self::RollbackOntology { target_version } => f
                .debug_struct("RollbackOntology")
                .field("target_version", target_version)
                .finish(),
            Self::SyncExternal => f.write_str("SyncExternal"),
            Self::ShowStatus => f.write_str("ShowStatus"),
            Self::ShowHelp => f.write_str("ShowHelp"),
            Self::Quit => f.write_str("Quit"),
        }
    }
}

/// What the last frame showed of a confirmation card.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConfirmSeen {
    /// The task whose answers were all on the screen.
    pub task: Option<u64>,
    /// How far the text of the card scrolls; 0 when all of it is on the screen.
    pub end: u16,
    /// Rows of the text on the screen.
    pub page: u16,
}

/// What the last frame showed of the text in the main pane.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BodySeen {
    /// The first row on the screen once the last one is; 0 when all of it fits.
    pub end: u16,
    pub page: u16,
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
    pub bot_skills_v2: Vec<jeo_bot_store::BotSkillV2Record>,
    pub plugins_v2: Vec<jeo_bot_store::PluginV2Record>,
    pub sandbox_summary: String,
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
    pub tasks: Vec<TaskRecord>,
    pub task_events: BTreeMap<u64, Vec<TaskEventRecord>>,
    /// Final answers of team runs, by the task that wrote the last step. They are shown
    /// instead of that task's own text, which lacks the list of unfinished parts.
    pub team_answers: BTreeMap<u64, String>,
    /// What `/team` shows in the main pane in place of this task: the open runs and what the
    /// owner can type.
    pub team_card: Option<(u64, String)>,
    pub selected_task_idx: usize,
    /// The owner has gone to another task than the newest one since the last message.
    pub selection_moved: bool,
    /// The same for the list of the page Activity.
    pub tasks_view_moved: bool,
    /// When a card came to the screen by itself, or a message was sent.
    pub card_came_at: Option<Instant>,
    pub tasks_view_idx: usize,
    pub counts: TaskCounts,
    pub confirm_cursor: usize,
    /// First visible row of the card's text, with the task it was scrolled for.
    pub confirm_scroll: Option<(u64, u16)>,
    pub confirm_seen: Cell<ConfirmSeen>,
    pub body_scroll: u16,
    pub body_seen: Cell<BodySeen>,
    pub focus: FocusPane,
    pub modal: ActiveModal,
    pub model_choices: Vec<ModelPickerItem>,
    pub input: String,
    pub cursor_chars: usize,
    pub notice: Option<String>,
    pub spinner_frame: usize,
    pub should_quit: bool,
    pub available_bots: Vec<String>,
}

/// The first visible row after a step of `by` rows, never behind `end`.
fn scrolled(row: u16, end: u16, down: bool, by: u16) -> u16 {
    let (row, by) = (row.min(end), by.max(1));
    if down {
        row.saturating_add(by).min(end)
    } else {
        row.saturating_sub(by)
    }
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
            bot_skills_v2: Vec::new(),
            plugins_v2: Vec::new(),
            sandbox_summary: String::new(),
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
            tasks: Vec::new(),
            task_events: BTreeMap::new(),
            team_answers: BTreeMap::new(),
            team_card: None,
            selected_task_idx: 0,
            selection_moved: false,
            tasks_view_moved: false,
            card_came_at: None,
            tasks_view_idx: 0,
            counts: TaskCounts::default(),
            confirm_cursor: 0,
            confirm_scroll: None,
            confirm_seen: Cell::default(),
            body_scroll: 0,
            body_seen: Cell::default(),
            focus: FocusPane::Input,
            modal: ActiveModal::None,
            model_choices: Vec::new(),
            input: String::new(),
            cursor_chars: 0,
            notice: None,
            spinner_frame: 0,
            should_quit: false,
            available_bots: Vec::new(),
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
        let prev_id = self.selected_id();
        let prev_filtered_id = self.filtered_tasks().get(self.tasks_view_idx).map(|t| t.id);
        self.tasks = tasks;
        if let Some(id) = prev_id {
            if let Some(idx) = self.tasks.iter().position(|t| t.id == id) {
                self.selected_task_idx = idx;
            } else {
                // Another task takes its place, maybe one with a card.
                self.card_came_at = Some(Instant::now());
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
            let last = self.filtered_tasks().len().saturating_sub(1);
            let at = match self.tasks_view_moved {
                true => self.tasks_view_idx.min(last),
                false => 0,
            };
            if at != self.tasks_view_idx {
                (self.tasks_view_idx, self.confirm_cursor, self.body_scroll) = (at, 0, 0);
            }
            self.clamp_confirm_cursor();
        }
        self.set_notice(format!("[{}] {}", view.index(), view.title(self.lang)));
        match view {
            TuiView::Skills | TuiView::Ontology | TuiView::Cua => {
                vec![TuiAction::RefreshEvolve]
            }
            TuiView::AgentsJev => vec![
                TuiAction::ShowAgents { refresh: false },
                TuiAction::RefreshEvolve,
            ],
            TuiView::Tasks => vec![TuiAction::RefreshTasks],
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

    /// Says that a card waits, with keys that work where the owner is now.
    pub(super) fn confirm_notice(&self, id: u64) -> String {
        let shown = self.active_view == TuiView::Chat && self.selected_id() == Some(id);
        let (keys, kor) = match shown {
            true => ("or Up/Down + Enter", "또는 위/아래 + Enter"),
            false => (
                "or F2, then Up/Down to open it",
                "또는 F2 후 위/아래로 열기",
            ),
        };
        self.lang.pick(
            format!("Task #{id} waits for you — /confirm {id} <n> {keys}"),
            format!("작업 #{id}에 확인이 필요합니다 — /confirm {id} <n> {kor}"),
        )
    }

    /// The task that is selected in the Chat view.
    fn selected_id(&self) -> Option<u64> {
        self.tasks.get(self.selected_task_idx).map(|t| t.id)
    }

    /// Put a task on the screen that the owner has just sent.
    pub fn show_sent(&mut self, task: &TaskRecord) {
        if self.tasks.iter().all(|t| t.id != task.id) {
            self.upsert_task(task.clone());
            self.recompute_counts();
        }
        self.follow_newest();
        self.select(task.id);
    }

    /// The owner has sent something: what was chosen before keeps no page from showing it.
    pub(crate) fn follow_newest(&mut self) {
        (self.selection_moved, self.tasks_view_moved) = (false, false);
    }

    /// Put a task on the screen that has news for the owner, such as a card that waits. It must
    /// not take the place of a task that the owner has chosen, or come up while the owner writes
    /// or decides something.
    pub(crate) fn show_unless_busy(&mut self, id: u64) {
        let selected = self.tasks.get(self.selected_task_idx);
        let busy = self.selection_moved
            || !self.input.is_empty()
            || self.modal != ActiveModal::None
            || self.focus == FocusPane::Sidebar
            || self.active_view == TuiView::Tasks
            || self.team_card.is_some()
            || selected.is_some_and(|t| t.id != id && t.state == TaskState::NeedsConfirm);
        // A card that is on the screen already keeps its place, and starts its rest.
        if !busy || self.selected_id() == Some(id) {
            self.select(id);
        }
    }

    fn select(&mut self, id: u64) {
        let Some(at) = self.tasks.iter().position(|t| t.id == id) else {
            return;
        };
        if at != self.selected_task_idx {
            (
                self.selected_task_idx,
                self.confirm_cursor,
                self.body_scroll,
            ) = (at, 0, 0);
        }
        if self.tasks[at].state == TaskState::NeedsConfirm {
            self.card_came_at = Some(Instant::now());
        }
    }

    /// How a task stands after an answer of the owner, or after a request to stop it.
    pub fn state_notice(&self, task: &TaskRecord) -> String {
        let (word, state) = (self.lang.pick("Task", "작업"), self.word_of(task));
        format!("{word} #{}: {state}", task.id)
    }

    fn word_of(&self, task: &TaskRecord) -> &'static str {
        state_word(task.state, self.lang, true)
    }

    fn rollback_left(&self) -> &'static str {
        self.lang
            .pick("The memory stays as it is", "기억을 그대로 둡니다")
    }

    fn already_over(&self, task: &TaskRecord) -> String {
        let (id, state) = (task.id, self.word_of(task));
        self.lang.pick(
            format!("Task #{id} is already over ({state})"),
            format!("이미 끝난 작업입니다: #{id} ({state})"),
        )
    }

    pub fn apply_event(&mut self, ev: TaskActivityEvent) {
        // Background task updates must never alter `self.input` or `self.cursor_chars`.
        match ev {
            TaskActivityEvent::Submitted(record) => {
                let id = record.id;
                let title = single_line(&record.title);
                self.upsert_task(record);
                self.set_notice(self.lang.pick(
                    format!("Submitted #{id}: {title}"),
                    format!("작업 #{id} 접수: {title}"),
                ));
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
                    self.set_notice(self.lang.pick(
                        format!("Task #{id}: another AI takes over (↺{fallbacks})"),
                        format!("작업 #{id}: 다른 AI로 전환 (↺{fallbacks})"),
                    ));
                } else if !stage.is_empty() && state == TaskState::Running {
                    let task = self.lang.pick("Task", "작업");
                    let step = step_word(&stage, self.lang);
                    self.set_notice(format!("{task} #{id}: {step}"));
                }
            }
            TaskActivityEvent::Event(event) => {
                let task_id = event.task_id;
                let msg = first_line(&event.message);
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
                self.show_unless_busy(id);
                self.set_notice(self.confirm_notice(id));
            }
            TaskActivityEvent::Completed(record) => {
                let id = record.id;
                self.upsert_task(record);
                self.set_notice(
                    self.lang
                        .pick(format!("Task #{id} completed"), format!("작업 #{id} 완료")),
                );
            }
            TaskActivityEvent::Failed(record) => {
                let id = record.id;
                self.upsert_task(record);
                self.set_notice(
                    self.lang
                        .pick(format!("Task #{id} failed"), format!("작업 #{id} 실패")),
                );
            }
            TaskActivityEvent::Cancelled(record) => {
                let id = record.id;
                self.upsert_task(record);
                self.set_notice(self.lang.pick(
                    format!("Task #{id} cancelled"),
                    format!("작업 #{id} 취소됨"),
                ));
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

    fn parse_provider_set_slash(&mut self, norm: String, flag_parts: &[&str]) -> Vec<TuiAction> {
        let mut model: Option<String> = None;
        let mut base_url: Option<String> = None;
        let mut api_key_env: Option<String> = None;
        let mut use_local = false;
        let mut sync_router = false;
        let mut i = 0usize;
        while i < flag_parts.len() {
            match flag_parts[i] {
                "--local" => {
                    use_local = true;
                    i += 1;
                }
                "--sync-router" => {
                    sync_router = true;
                    i += 1;
                }
                "--model" if i + 1 < flag_parts.len() => {
                    model = Some(flag_parts[i + 1].to_string());
                    i += 2;
                }
                "--base-url" if i + 1 < flag_parts.len() => {
                    base_url = Some(flag_parts[i + 1].to_string());
                    i += 2;
                }
                "--api-key-env" if i + 1 < flag_parts.len() => {
                    api_key_env = Some(flag_parts[i + 1].to_string());
                    i += 2;
                }
                other => {
                    if jeo_bot_policy::redact_secrets(other).text != other {
                        self.set_notice(
                            "Raw API keys are forbidden in /provider set; use /login <provider>",
                        );
                    } else {
                        self.set_notice(
                            "Usage: /provider set <p> [--model <m>] [--base-url <url>] [--api-key-env <VAR>] [--local] [--sync-router]",
                        );
                    }
                    return Vec::new();
                }
            }
        }
        let auth_source = if use_local {
            Some(ApiAuthSource::Local)
        } else if api_key_env.is_some() {
            Some(ApiAuthSource::EnvVar)
        } else {
            None
        };
        vec![TuiAction::ConfigureProvider {
            provider: norm,
            model,
            auth_source,
            api_key: None,
            api_key_env,
            base_url,
            sync_router,
        }]
    }

    pub fn open_login_menu(&mut self, focus_api: bool) {
        let mut items = Vec::with_capacity(CliAgentKind::ALL.len() + API_PROVIDER_NAMES.len());
        for kind in CliAgentKind::ALL {
            let st = self
                .agents_snapshot
                .as_ref()
                .and_then(|s| s.agents.iter().find(|a| a.agent == kind));
            let (status_text, detail) = if let Some(a) = st {
                let st_txt = if a.logged_in {
                    "ON"
                } else if a.installed {
                    "OUT"
                } else {
                    "NO"
                };
                let avail = a.models.iter().filter(|m| m.available).count();
                let det = if a.logged_in {
                    format!("{avail} model(s)")
                } else if a.installed {
                    "press Enter to login".to_string()
                } else {
                    "CLI not installed".to_string()
                };
                (st_txt.to_string(), det)
            } else {
                ("?".to_string(), "press Enter to login".to_string())
            };
            items.push(LoginMenuItem {
                kind: LoginTargetKind::OAuth(kind),
                id: kind.as_str().to_string(),
                display_name: kind.display_name().to_string(),
                badge: "[OAuth]".to_string(),
                status_text,
                detail,
            });
        }
        let first_api_idx = items.len();
        for &prov in &API_PROVIDER_NAMES {
            let ap = self.api_providers.iter().find(|p| p.provider == prov);
            let is_local = is_local_api_provider(prov);
            let (status_text, detail) = if let Some(p) = ap {
                let st_txt = if p.available {
                    "ON"
                } else if p.configured {
                    "CFG"
                } else {
                    "OFF"
                };
                let det = p
                    .base_url
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&p.default_base_url)
                    .to_string();
                (st_txt.to_string(), det)
            } else {
                (
                    "OFF".to_string(),
                    api_provider_default_base_url(prov).to_string(),
                )
            };
            items.push(LoginMenuItem {
                kind: LoginTargetKind::ApiLocal(prov.to_string()),
                id: prov.to_string(),
                display_name: api_provider_display_name(prov).to_string(),
                badge: if is_local {
                    "[Local]".to_string()
                } else {
                    "[API]".to_string()
                },
                status_text,
                detail,
            });
        }
        let selected = if focus_api {
            first_api_idx.min(items.len().saturating_sub(1))
        } else {
            0
        };
        self.modal = ActiveModal::LoginMenu { items, selected };
    }

    pub fn open_provider_config(&mut self, provider: &str) {
        let Ok(norm) = jeo_bot_policy::validate_api_vault_provider_name(provider) else {
            self.set_notice("Unsupported API/local provider");
            return;
        };
        let ap = self.api_providers.iter().find(|p| p.provider == norm);
        let supports_api_key = provider_supports_api_key(&norm);
        let supports_keyless_local = provider_supports_keyless_local(&norm);
        let default_base_url = ap
            .map(|p| p.default_base_url.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| api_provider_default_base_url(&norm).to_string());
        let base_url = ap
            .and_then(|p| p.base_url.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| default_base_url.clone());
        let default_model = ap
            .map(|p| p.default_model.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| api_provider_default_model(&norm).to_string());
        let has_stored_key = ap.is_some_and(|p| p.has_stored_key);
        let env_key_present = ap.is_some_and(|p| p.env_key_present);
        let auth_source = if !supports_api_key {
            ApiAuthSource::Local
        } else if supports_keyless_local {
            if has_stored_key {
                ApiAuthSource::StoredKey
            } else if ap.is_some_and(|p| p.auth_source == "env_var") || env_key_present {
                ApiAuthSource::EnvVar
            } else {
                ApiAuthSource::Local
            }
        } else if has_stored_key {
            ApiAuthSource::StoredKey
        } else if env_key_present {
            ApiAuthSource::EnvVar
        } else {
            ApiAuthSource::StoredKey
        };
        let api_key_env = ap
            .and_then(|p| p.api_key_env.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| jeo_bot_policy::default_api_key_env_for_provider(&norm).map(str::to_string))
            .unwrap_or_default();
        self.modal = ActiveModal::ProviderConfig(ProviderConfigModal {
            provider: norm.clone(),
            display_name: api_provider_display_name(&norm).to_string(),
            supports_api_key,
            supports_keyless_local,
            has_stored_key,
            auth_source,
            api_key_buf: String::new(),
            api_key_env,
            base_url,
            default_base_url,
            default_model,
            sync_router: true,
            focused_field: 0,
            action_cursor: 0,
            error_msg: None,
        });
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
            if let ActiveModal::ProviderConfig(ref mut cfg) = self.modal {
                cfg.clear_secret();
            }
            if matches!(self.modal, ActiveModal::ModelPicker { .. }) {
                self.modal = ActiveModal::None;
            } else {
                self.open_model_picker();
            }
            return Vec::new();
        }

        if ctrl && matches!(key.code, KeyCode::Char('t' | 'T')) {
            if let ActiveModal::ProviderConfig(ref mut cfg) = self.modal {
                cfg.clear_secret();
            }
            if matches!(self.modal, ActiveModal::ThinkingPicker { .. }) {
                self.modal = ActiveModal::None;
            } else {
                self.open_thinking_picker();
            }
            return Vec::new();
        }

        if ctrl && matches!(key.code, KeyCode::Char('b' | 'B')) && !self.available_bots.is_empty() {
            let mut bots = self.available_bots.iter();
            let next = bots
                .position(|b| b == &self.active_bot)
                .map_or(0, |i| i + 1);
            let next = self.available_bots[next % self.available_bots.len()].clone();
            return vec![TuiAction::SwitchBot(Some(next))];
        }

        if let KeyCode::F(n @ 1..=6) = key.code {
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
            ActiveModal::LoginMenu { items, selected } => {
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
                        if let Some(choice) = items.get(*selected).cloned() {
                            match choice.kind {
                                LoginTargetKind::OAuth(agent) => {
                                    self.modal = ActiveModal::None;
                                    return vec![TuiAction::LoginAgent {
                                        agent,
                                        device_auth: false,
                                    }];
                                }
                                LoginTargetKind::ApiLocal(provider) => {
                                    self.open_provider_config(&provider);
                                }
                            }
                        } else {
                            self.modal = ActiveModal::None;
                        }
                    }
                    _ => {}
                }
                return Vec::new();
            }
            ActiveModal::ProviderConfig(cfg) => {
                if ctrl && matches!(key.code, KeyCode::Char('s' | 'S')) {
                    let action = build_configure_action_from_modal(cfg);
                    return vec![action];
                }
                let fields = cfg.fields();
                let flen = fields.len();
                let cur_idx = cfg.focused_field.min(flen.saturating_sub(1));
                let cur_field = fields[cur_idx];
                match key.code {
                    KeyCode::Esc => {
                        cfg.clear_secret();
                        self.modal = ActiveModal::None;
                    }
                    KeyCode::Tab | KeyCode::Down => {
                        cfg.focused_field = (cur_idx + 1) % flen;
                    }
                    KeyCode::BackTab | KeyCode::Up => {
                        cfg.focused_field = if cur_idx == 0 { flen - 1 } else { cur_idx - 1 };
                    }
                    _ => match cur_field {
                        ProviderConfigField::AuthSource => match key.code {
                            KeyCode::Left | KeyCode::Char('h') => cfg.cycle_auth_source(-1),
                            KeyCode::Right | KeyCode::Char('l' | ' ') => cfg.cycle_auth_source(1),
                            KeyCode::Enter => cfg.focused_field = (cur_idx + 1) % flen,
                            _ => {}
                        },
                        ProviderConfigField::ApiKey => match key.code {
                            KeyCode::Backspace => {
                                cfg.api_key_buf.pop();
                            }
                            KeyCode::Enter => {
                                cfg.focused_field = (cur_idx + 1) % flen;
                            }
                            KeyCode::Char(c) if !ctrl && !alt && !c.is_control() => {
                                cfg.api_key_buf.push(c);
                            }
                            _ => {}
                        },
                        ProviderConfigField::ApiKeyEnv => match key.code {
                            KeyCode::Backspace => {
                                cfg.api_key_env.pop();
                            }
                            KeyCode::Enter => {
                                cfg.focused_field = (cur_idx + 1) % flen;
                            }
                            KeyCode::Char(c) if !ctrl && !alt && !c.is_control() => {
                                cfg.api_key_env.push(c);
                            }
                            _ => {}
                        },
                        ProviderConfigField::BaseUrl => match key.code {
                            KeyCode::Backspace => {
                                cfg.base_url.pop();
                            }
                            KeyCode::Enter => {
                                cfg.focused_field = (cur_idx + 1) % flen;
                            }
                            KeyCode::Char(c) if !ctrl && !alt && !c.is_control() => {
                                cfg.base_url.push(c);
                            }
                            _ => {}
                        },
                        ProviderConfigField::DefaultModel => match key.code {
                            KeyCode::Backspace => {
                                cfg.default_model.pop();
                            }
                            KeyCode::Enter => {
                                cfg.focused_field = (cur_idx + 1) % flen;
                            }
                            KeyCode::Char(c) if !ctrl && !alt && !c.is_control() => {
                                cfg.default_model.push(c);
                            }
                            _ => {}
                        },
                        ProviderConfigField::SyncRouter => match key.code {
                            KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right => {
                                cfg.sync_router = !cfg.sync_router;
                            }
                            KeyCode::Enter => {
                                cfg.focused_field = (cur_idx + 1) % flen;
                            }
                            _ => {}
                        },
                        ProviderConfigField::Actions => match key.code {
                            KeyCode::Left | KeyCode::Char('h') => {
                                cfg.action_cursor = cfg.action_cursor.saturating_sub(1);
                            }
                            KeyCode::Right | KeyCode::Char('l') => {
                                cfg.action_cursor = (cfg.action_cursor + 1).min(3);
                            }
                            KeyCode::Enter => match cfg.action_cursor {
                                0 => {
                                    let action = build_configure_action_from_modal(cfg);
                                    return vec![action];
                                }
                                1 => {
                                    let prov = cfg.provider.clone();
                                    return vec![TuiAction::TestProvider { provider: prov }];
                                }
                                2 => {
                                    let prov = cfg.provider.clone();
                                    cfg.clear_secret();
                                    self.modal = ActiveModal::None;
                                    return vec![TuiAction::UnsetProvider {
                                        provider: prov,
                                        sync_router: true,
                                    }];
                                }
                                _ => {
                                    cfg.clear_secret();
                                    self.modal = ActiveModal::None;
                                }
                            },
                            _ => {}
                        },
                    },
                }
                return Vec::new();
            }
            ActiveModal::None => {}
        }

        if alt {
            if let KeyCode::Char(ch @ '1'..='6') = key.code {
                let idx = usize::from((ch as u8) - b'1');
                return self.switch_view(TuiView::ALL[idx]);
            }
            if let KeyCode::Char(ch @ '7'..='9') = key.code {
                let idx = usize::from((ch as u8) - b'1');
                if idx < self.tasks.len() {
                    self.selected_task_idx = idx;
                    self.selection_moved = true;
                    self.confirm_cursor = 0;
                    self.body_scroll = 0;
                }
                return Vec::new();
            }
        }

        if key.code == KeyCode::Esc {
            if self.pending_rollback_version.is_some() {
                self.pending_rollback_version = None;
                self.set_notice(self.rollback_left());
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

        if matches!(self.active_view, TuiView::Chat | TuiView::Tasks) {
            if let KeyCode::PageUp | KeyCode::PageDown = key.code {
                self.scroll_page(key.code == KeyCode::PageDown);
                return Vec::new();
            }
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
                    self.selection_moved = self.selected_task_idx > 0;
                    self.confirm_cursor = 0;
                    self.body_scroll = 0;
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.selected_task_idx + 1 < self.tasks.len() {
                    self.selected_task_idx += 1;
                    self.selection_moved = true;
                    self.confirm_cursor = 0;
                    self.body_scroll = 0;
                }
            }
            KeyCode::Char('x') => {
                if let Some(task) = self.selected_task() {
                    if !task.state.is_terminal() {
                        return vec![TuiAction::CancelTask { task_id: task.id }];
                    }
                    self.set_notice(self.already_over(task));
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
            TuiView::Chat => {}
        }
        let confirm_target = self.selected_confirm_target();
        if let Some((_, options_len)) = confirm_target {
            match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.confirm_cursor = self.confirm_cursor.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.confirm_cursor = (self.confirm_cursor + 1).min(options_len - 1);
                }
                KeyCode::Enter => return self.confirm_shown(self.confirm_cursor),
                _ => {}
            }
            return Vec::new();
        }

        match key.code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.scroll_body(false, 1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.scroll_body(true, 1);
            }
            _ => {}
        }
        Vec::new()
    }

    fn handle_tasks_view_key(&mut self, key: KeyEvent) -> Vec<TuiAction> {
        match key.code {
            KeyCode::Char('f') => {
                self.task_filter = self.task_filter.next();
                (self.tasks_view_idx, self.tasks_view_moved) = (0, false);
                self.confirm_cursor = 0;
                self.body_scroll = 0;
                self.clamp_confirm_cursor();
                let word = self.lang.pick("Filter", "필터");
                self.set_notice(format!("{word}: {}", self.task_filter.label(self.lang)));
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.tasks_view_idx = self.tasks_view_idx.saturating_sub(1);
                self.tasks_view_moved = self.tasks_view_idx > 0;
                self.confirm_cursor = 0;
                self.body_scroll = 0;
                self.clamp_confirm_cursor();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let len = self.filtered_tasks().len();
                if self.tasks_view_idx + 1 < len {
                    self.tasks_view_idx += 1;
                    self.tasks_view_moved = true;
                    self.confirm_cursor = 0;
                    self.body_scroll = 0;
                    self.clamp_confirm_cursor();
                }
            }
            KeyCode::Char(ch @ '1'..='3') => {
                let choice_index = usize::from((ch as u8) - b'1');
                if let Some((_, len)) = self.selected_confirm_target() {
                    if choice_index < len {
                        return self.confirm_shown(choice_index);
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
            KeyCode::Char('F') => {
                if let Some(task) = self.selected_task() {
                    if task.state == TaskState::Failed {
                        return vec![TuiAction::SteerTask {
                            task_id: task.id,
                            command: jeo_bot_bots::SteerCommand::FallbackModel {
                                provider: None,
                                model: None,
                            },
                        }];
                    }
                }
            }
            KeyCode::Char('s' | 'S') => {
                if let Some(task) = self.selected_task() {
                    if matches!(task.state, TaskState::Failed | TaskState::NeedsConfirm) {
                        return vec![TuiAction::SteerTask {
                            task_id: task.id,
                            command: jeo_bot_bots::SteerCommand::SkipStep,
                        }];
                    }
                }
            }
            KeyCode::Char('p' | 'P') => {
                if let Some(task) = self.selected_task() {
                    let cmd = if matches!(task.state, TaskState::Queued | TaskState::Running) {
                        Some(jeo_bot_bots::SteerCommand::Pause)
                    } else if task.state == TaskState::NeedsConfirm {
                        Some(jeo_bot_bots::SteerCommand::Resume)
                    } else {
                        None
                    };
                    if let Some(command) = cmd {
                        return vec![TuiAction::SteerTask {
                            task_id: task.id,
                            command,
                        }];
                    }
                }
            }
            KeyCode::Char('r' | 'R') => {
                if let Some(task) = self.selected_task() {
                    if task.state == TaskState::Failed {
                        return vec![TuiAction::SteerTask {
                            task_id: task.id,
                            command: jeo_bot_bots::SteerCommand::Retry,
                        }];
                    }
                }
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
                    let v = snap.version;
                    self.set_notice(self.lang.pick(
                        format!("Take the memory back to v{v}? [y] yes, [n]/Esc no"),
                        format!("기억을 v{v} 상태로 되돌릴까요? [y] 예, [n]/Esc 아니요"),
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
                    self.set_notice(self.rollback_left());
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
            KeyCode::Right | KeyCode::Char('l') if self.agent_cursor < oauth_len => {
                if let Some(ag) = agents.get(self.agent_cursor) {
                    if !ag.managed_accounts.is_empty() {
                        self.account_cursor =
                            (self.account_cursor + 1).min(ag.managed_accounts.len() - 1);
                    }
                }
            }
            KeyCode::Enter => {
                if self.agent_cursor < oauth_len {
                    if let Some(ag) = agents.get(self.agent_cursor) {
                        if !ag.logged_in {
                            return vec![TuiAction::LoginAgent {
                                agent: ag.agent,
                                device_auth: false,
                            }];
                        }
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
                    let prov = ap.provider.clone();
                    self.open_provider_config(&prov);
                }
            }
            KeyCode::Char('l' | 'L') if self.agent_cursor >= oauth_len => {
                if let Some(ap) = self.api_providers.get(self.agent_cursor - oauth_len) {
                    let prov = ap.provider.clone();
                    self.open_provider_config(&prov);
                }
            }
            KeyCode::Char('c' | 'C' | 'e' | 'E') => {
                if let Some(ap) = self
                    .agent_cursor
                    .checked_sub(oauth_len)
                    .and_then(|i| self.api_providers.get(i))
                {
                    let prov = ap.provider.clone();
                    self.open_provider_config(&prov);
                }
            }
            KeyCode::Char('t' | 'T') => {
                if self.agent_cursor < oauth_len {
                    if let Some(ag) = agents.get(self.agent_cursor) {
                        return vec![TuiAction::TestProvider {
                            provider: ag.agent.provider_name().to_string(),
                        }];
                    }
                } else if let Some(ap) = self.api_providers.get(self.agent_cursor - oauth_len) {
                    return vec![TuiAction::TestProvider {
                        provider: ap.provider.clone(),
                    }];
                }
            }
            KeyCode::Char('r' | 'R') => return vec![TuiAction::ShowAgents { refresh: true }],
            KeyCode::Char('s' | 'S') => return vec![TuiAction::SyncRouter],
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
            return self.confirm_shown(self.confirm_cursor);
        }

        self.clear_input();
        self.card_came_at = Some(Instant::now());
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
            "/login" => {
                let parts: Vec<&str> = rest_raw.split_whitespace().collect();
                if parts.is_empty() {
                    self.open_login_menu(false);
                    return Vec::new();
                }
                if contains_forbidden_secret_flag(&parts) {
                    self.set_notice(
                        "Do not pass raw API keys in /login; use /login <provider> for the masked modal",
                    );
                    return Vec::new();
                }
                let device_auth = parts.contains(&"--device-auth");
                let Some(target_raw) = parts.iter().copied().find(|p| !p.starts_with('-')) else {
                    self.open_login_menu(false);
                    return Vec::new();
                };
                match classify_tui_login_target(target_raw) {
                    Some(TuiLoginTarget::ApiLocal(norm)) => {
                        self.open_provider_config(&norm);
                        Vec::new()
                    }
                    Some(TuiLoginTarget::OAuth(agent)) => {
                        vec![TuiAction::LoginAgent { agent, device_auth }]
                    }
                    None => {
                        self.set_notice(
                            "Usage: /login [agy|claude|codex|jeo|gemini-cli|opencode|pi|openai|anthropic|gemini|openrouter|ollama|llama-cpp|vllm]",
                        );
                        Vec::new()
                    }
                }
            }
            "/api" => {
                let parts: Vec<&str> = rest_raw.split_whitespace().collect();
                if parts.is_empty() {
                    self.open_login_menu(true);
                    return Vec::new();
                }
                if contains_forbidden_secret_flag(&parts) {
                    self.set_notice(
                        "Do not pass raw API keys in /api; use /api <provider> for the masked modal",
                    );
                    return Vec::new();
                }
                match jeo_bot_policy::validate_api_vault_provider_name(parts[0]) {
                    Ok(norm) => {
                        if parts.len() == 1 {
                            self.open_provider_config(&norm);
                            Vec::new()
                        } else {
                            self.parse_provider_set_slash(norm, &parts[1..])
                        }
                    }
                    Err(_) => {
                        self.set_notice(
                            "Usage: /api [openai|anthropic|gemini|openrouter|ollama|llama-cpp|vllm] [--model <m>] [--base-url <url>] [--api-key-env <VAR>] [--local] [--sync-router]",
                        );
                        Vec::new()
                    }
                }
            }
            "/logout" => {
                let parts: Vec<&str> = rest_raw.split_whitespace().collect();
                if parts.len() != 1 {
                    self.set_notice(
                        "Usage: /logout <agy|claude|codex|jeo|gemini-cli|opencode|pi|openai|anthropic|gemini|openrouter|ollama|llama-cpp|vllm>",
                    );
                    return Vec::new();
                }
                match classify_tui_login_target(parts[0]) {
                    Some(TuiLoginTarget::OAuth(agent)) => vec![TuiAction::LogoutAgent { agent }],
                    Some(TuiLoginTarget::ApiLocal(norm)) => vec![TuiAction::UnsetProvider {
                        provider: norm,
                        sync_router: true,
                    }],
                    None => {
                        self.set_notice("Unknown logout target — run /login to inspect providers");
                        Vec::new()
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
                } else if (parts[0].eq_ignore_ascii_case("config")
                    || parts[0].eq_ignore_ascii_case("setup"))
                    && parts.len() >= 2
                {
                    match jeo_bot_policy::validate_api_vault_provider_name(parts[1]) {
                        Ok(norm) => self.open_provider_config(&norm),
                        Err(_) => {
                            self.set_notice(
                                "Usage: /provider config <openai|anthropic|gemini|openrouter|ollama|llama-cpp|vllm>",
                            );
                        }
                    }
                    Vec::new()
                } else if parts[0].eq_ignore_ascii_case("set") {
                    if contains_forbidden_secret_flag(&parts[1..]) {
                        self.set_notice(
                            "Raw API keys are forbidden in /provider set; use /login <provider> for the masked modal",
                        );
                        return Vec::new();
                    }
                    if parts.len() < 2 {
                        self.open_login_menu(true);
                        return Vec::new();
                    }
                    let Ok(norm) = jeo_bot_policy::validate_api_vault_provider_name(parts[1])
                    else {
                        self.set_notice(
                            "Usage: /provider set <openai|anthropic|gemini|openrouter|ollama|llama-cpp|vllm> [--model <m>] [--base-url <url>] [--api-key-env <VAR>] [--local] [--sync-router]",
                        );
                        return Vec::new();
                    };
                    if parts.len() == 2 {
                        self.open_provider_config(&norm);
                        return Vec::new();
                    }
                    self.parse_provider_set_slash(norm, &parts[2..])
                } else if (parts[0].eq_ignore_ascii_case("unset")
                    || parts[0].eq_ignore_ascii_case("rm")
                    || parts[0].eq_ignore_ascii_case("remove"))
                    && parts.len() >= 2
                {
                    match jeo_bot_policy::validate_api_vault_provider_name(parts[1]) {
                        Ok(norm) => vec![TuiAction::UnsetProvider {
                            provider: norm,
                            sync_router: true,
                        }],
                        Err(_) => {
                            self.set_notice("Usage: /provider unset <provider>");
                            Vec::new()
                        }
                    }
                } else if (parts[0].eq_ignore_ascii_case("test")
                    || parts[0].eq_ignore_ascii_case("probe"))
                    && parts.len() >= 2
                {
                    let resolved = match classify_tui_login_target(parts[1]) {
                        Some(TuiLoginTarget::OAuth(agent)) => Ok(agent.provider_name().to_string()),
                        Some(TuiLoginTarget::ApiLocal(norm)) => Ok(norm),
                        None => jeo_bot_policy::validate_router_provider_name(parts[1]),
                    };
                    match resolved {
                        Ok(norm) => vec![TuiAction::TestProvider { provider: norm }],
                        Err(_) => {
                            self.set_notice("Usage: /provider test <provider>");
                            Vec::new()
                        }
                    }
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
                    self.set_notice(
                        "Usage: /provider [list|refresh|config <p>|set <p> ...|unset <p>|test <p>|select <p> [m]]",
                    );
                    Vec::new()
                }
            }
            "/agents" => {
                let refresh = matches!(
                    rest_raw.to_ascii_lowercase().as_str(),
                    "refresh" | "reload" | "--refresh"
                );
                if !rest_raw.is_empty() && !refresh {
                    self.set_notice("Usage: /agents [refresh]");
                    return Vec::new();
                }
                vec![TuiAction::ShowAgents { refresh }]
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
                    self.set_notice(self.lang.pick(
                        format!("Unknown task #{task_id}; confirmation rejected"),
                        format!("없는 작업입니다: #{task_id}"),
                    ));
                    return Vec::new();
                };
                if task.state != TaskState::NeedsConfirm {
                    self.set_notice(self.lang.pick(
                        format!("Task #{task_id} is not awaiting confirmation"),
                        format!("확인을 기다리는 작업이 아닙니다: #{task_id}"),
                    ));
                    return Vec::new();
                }
                let opt_len = task.confirm_options.len();
                if choice_1based == 0 || choice_1based > opt_len {
                    self.set_notice(self.lang.pick(
                        format!("Invalid option {choice_1based} for task #{task_id} (expected 1..={opt_len})"),
                        format!("작업 #{task_id}의 선택지는 1번부터 {opt_len}번까지입니다"),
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
                    self.set_notice(self.lang.pick(
                        format!("Unknown task #{task_id}"),
                        format!("없는 작업입니다: #{task_id}"),
                    ));
                    return Vec::new();
                };
                if task.state.is_terminal() {
                    self.set_notice(self.already_over(task));
                    return Vec::new();
                }
                vec![TuiAction::CancelTask { task_id }]
            }
            "/team" => vec![TuiAction::Team {
                arg: rest_raw.to_string(),
            }],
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
                    vec![TuiAction::SwitchBot(Some(crate::bot_name(rest_raw)))]
                }
            }
            "/view" => {
                if rest_raw.is_empty() {
                    self.set_notice(
                        "Usage: /view <1..6|chat|activity|skills|memory|accounts|screen>",
                    );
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
                            self.set_notice(self.lang.pick(
                                format!("Take the memory back to v{ver}? /ontology confirm or [y] says yes"),
                                format!("기억을 v{ver} 상태로 되돌릴까요? /ontology confirm 또는 [y]로 확정"),
                            ));
                        } else {
                            self.set_notice("This is not the number of a saved state");
                        }
                        Vec::new()
                    }
                    "confirm" => {
                        if let Some(target_version) = self.pending_rollback_version.take() {
                            vec![TuiAction::RollbackOntology { target_version }]
                        } else {
                            self.set_notice("First choose a saved state: /ontology rollback <ver>");
                            Vec::new()
                        }
                    }
                    "cancel" => {
                        self.pending_rollback_version = None;
                        self.set_notice(self.rollback_left());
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

    /// Send an answer of the card on the screen. Nobody can choose an answer unseen: a small
    /// window or another view has no room for it.
    fn confirm_shown(&mut self, choice_index: usize) -> Vec<TuiAction> {
        let Some((task_id, options_len)) = self.selected_confirm_target() else {
            return Vec::new();
        };
        if self.confirm_seen.get().task != Some(task_id) {
            self.set_notice(self.lang.pick(
                format!("The answers for task #{task_id} are not on the screen. Make the window larger, or type /confirm {task_id} <n>"),
                format!("작업 #{task_id}의 선택지가 화면에 없습니다. 창을 키우거나 /confirm {task_id} <n>을 입력하세요"),
            ));
            return Vec::new();
        }
        let came = self.card_came_at.map(|at| at.elapsed());
        if came.is_some_and(|since| since < CARD_REST) {
            return Vec::new();
        }
        vec![TuiAction::ConfirmTask {
            task_id,
            choice_index: choice_index.min(options_len - 1),
        }]
    }

    /// First visible row of the card's text for this task.
    pub fn confirm_scroll_of(&self, task_id: u64) -> u16 {
        let scrolled = self.confirm_scroll.filter(|(id, _)| *id == task_id);
        scrolled.map_or(0, |(_, row)| row)
    }

    /// Scroll the text of the confirmation card, and the text of the main pane when the card
    /// has nothing more to show.
    fn scroll_page(&mut self, down: bool) {
        let ConfirmSeen { end, page, .. } = self.confirm_seen.get();
        let body = self.body_seen.get();
        if let Some((id, _)) = self.selected_confirm_target().filter(|_| end > 0) {
            let row = self.confirm_scroll_of(id).min(end);
            let card_is_next = match down {
                true => row < end,
                false => self.body_scroll == 0,
            };
            if card_is_next || body.page == 0 {
                self.confirm_scroll = Some((id, scrolled(row, end, down, page)));
                return;
            }
        }
        self.scroll_body(down, body.page);
    }

    fn scroll_body(&mut self, down: bool, rows: u16) {
        self.body_scroll = scrolled(self.body_scroll, self.body_seen.get().end, down, rows);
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

    fn set_notice(&mut self, msg: impl Into<String>) {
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
                let tag = if is_local_api_provider(&r.provider) {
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

enum TuiLoginTarget {
    ApiLocal(String),
    OAuth(CliAgentKind),
}

fn classify_tui_login_target(raw: &str) -> Option<TuiLoginTarget> {
    let lower = raw.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "openai"
            | "codex-api"
            | "openai-compat"
            | "anthropic"
            | "gemini"
            | "google"
            | "openrouter"
            | "ollama"
            | "local"
            | "llama-cpp"
            | "llamacpp"
            | "llama.cpp"
            | "llama_cpp"
            | "llama-server"
            | "vllm"
            | "vllm-server"
            | "vllm_server"
    ) {
        let mapped = if lower == "codex-api" {
            "openai"
        } else {
            lower.as_str()
        };
        return jeo_bot_policy::validate_api_vault_provider_name(mapped)
            .ok()
            .map(TuiLoginTarget::ApiLocal);
    }
    jeo_bot_policy::validate_cli_agent_name(&lower)
        .ok()
        .map(TuiLoginTarget::OAuth)
}

fn contains_forbidden_secret_flag(tokens: &[&str]) -> bool {
    const FORBIDDEN: &[&str] = &[
        "--api-key",
        "--key",
        "--token",
        "--secret",
        "--apikey",
        "--password",
    ];
    for t in tokens {
        let lower = t.to_ascii_lowercase();
        for f in FORBIDDEN {
            if lower == *f || lower.starts_with(&format!("{f}=")) {
                return true;
            }
        }
        if jeo_bot_policy::redact_secrets(t).text != *t {
            return true;
        }
    }
    false
}

fn build_configure_action_from_modal(cfg: &mut ProviderConfigModal) -> TuiAction {
    let key_raw = std::mem::take(&mut cfg.api_key_buf);
    let api_key = if cfg.auth_source == ApiAuthSource::StoredKey {
        let t = key_raw.trim().to_string();
        (!t.is_empty()).then_some(t)
    } else {
        None
    };
    let api_key_env = if cfg.auth_source == ApiAuthSource::EnvVar {
        let t = cfg.api_key_env.trim().to_string();
        (!t.is_empty()).then_some(t)
    } else {
        None
    };
    let model = {
        let t = cfg.default_model.trim().to_string();
        (!t.is_empty()).then_some(t)
    };
    let base_url = Some(cfg.base_url.trim().to_string());
    cfg.error_msg = None;
    TuiAction::ConfigureProvider {
        provider: cfg.provider.clone(),
        model,
        auth_source: Some(cfg.auth_source),
        api_key,
        api_key_env,
        base_url,
        sync_router: cfg.sync_router,
    }
}
