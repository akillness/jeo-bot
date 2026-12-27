use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use jeo_bot_types::{
    parse_execution_mode, AgentRole, ExecutionMode, LoginRouterSnapshot, RouterConfig,
    RouterProfile, TaskActivityEvent, TaskCounts, TaskEventRecord, TaskRecord, TaskState,
    ThinkingLevel,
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
        args: "[refresh]",
        summary: "Show logged-in CLI agents and sync model picker",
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuiAction {
    SubmitPrompt { prompt: String },
    SubmitCodingPrompt { prompt: String },
    FollowUp { task_id: u64, prompt: String },
    ConfirmTask { task_id: u64, choice_index: usize },
    CancelTask { task_id: u64 },
    SetMode(ExecutionMode),
    SetRole(AgentRole),
    SetThinking(ThinkingLevel),
    ShowAgents { refresh: bool },
    SwitchBot(Option<String>),
    NewConversation,
    RefreshTasks,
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
    pub agents_snapshot: Option<LoginRouterSnapshot>,
    pub thinking: ThinkingLevel,
    pub thinking_source: String,
    pub memory_core_lines: usize,
    pub memory_recall_count: usize,
    pub token_saved_pct: Option<u8>,
    pub tasks: Vec<TaskRecord>,
    pub task_events: BTreeMap<u64, Vec<TaskEventRecord>>,
    pub selected_task_idx: usize,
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
            agents_snapshot: None,
            thinking,
            thinking_source: thinking_source.into(),
            memory_core_lines: 0,
            memory_recall_count: 0,
            token_saved_pct: None,
            tasks: Vec::new(),
            task_events: BTreeMap::new(),
            selected_task_idx: 0,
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
        }
    }

    pub fn set_model_choices(&mut self, choices: Vec<ModelPickerItem>) {
        self.model_choices = choices;
    }

    pub fn apply_agents_snapshot(&mut self, snap: LoginRouterSnapshot) {
        let agent_items = agent_picker_items_from_snapshot(&snap);
        self.model_choices
            .retain(|item| !matches!(item.mode, ExecutionMode::Agent { .. }));
        let mut merged = agent_items;
        merged.append(&mut self.model_choices);
        self.model_choices = merged;
        self.agents_snapshot = Some(snap);
    }

    pub fn replace_tasks(&mut self, tasks: Vec<TaskRecord>) {
        let prev_id = self.selected_task().map(|t| t.id);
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
        self.clamp_confirm_cursor();
        self.recompute_counts();
    }

    pub fn selected_task(&self) -> Option<&TaskRecord> {
        self.tasks.get(self.selected_task_idx)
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
                if idx < self.tasks.len() {
                    self.selected_task_idx = idx;
                    self.confirm_cursor = 0;
                    self.body_scroll = 0;
                }
                return Vec::new();
            }
        }

        if key.code == KeyCode::Esc {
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
                        self.set_notice(err);
                        Vec::new()
                    }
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
        let prev_selected_id = self.selected_task().map(|t| t.id);
        if let Some(pos) = self.tasks.iter().position(|t| t.id == record.id) {
            self.tasks[pos] = record;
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
                detail: format!("{} [{}]", st.agent.as_str(), model.source.as_str()),
                mode: ExecutionMode::agent(st.agent, Some(model.id.clone())),
            });
        }
    }
    items
}

pub fn build_picker_items_from_snapshot(
    router_cfg: Option<&RouterConfig>,
    snap: Option<&LoginRouterSnapshot>,
) -> Vec<ModelPickerItem> {
    let mut items = Vec::new();
    if let Some(s) = snap {
        items.extend(agent_picker_items_from_snapshot(s));
    }
    if let Some(cfg) = router_cfg {
        for r in &cfg.routes {
            if !r.enabled
                || jeo_bot_types::CliAgentKind::from_provider_name(&r.provider).is_some()
                || r.provider.eq_ignore_ascii_case("router")
            {
                continue;
            }
            items.push(ModelPickerItem {
                label: format!("pinned:{}/{}", r.provider, r.model),
                detail: format!("cost:{} prio:{}", r.cost_tier.as_str(), r.priority),
                mode: ExecutionMode::pinned(r.provider.clone(), Some(r.model.clone())),
            });
        }
    }
    for (prov, model, detail) in [
        ("anthropic", "claude-sonnet-4-6", "Anthropic API"),
        ("openai", "gpt-4o-mini", "OpenAI standard"),
        ("openai", "o3-mini", "OpenAI reasoning"),
        ("gemini", "gemini-2.5-flash", "Google Gemini"),
        ("ollama", "llama3.2", "Local Ollama"),
    ] {
        items.push(ModelPickerItem {
            label: format!("pinned:{prov}/{model}"),
            detail: detail.to_string(),
            mode: ExecutionMode::pinned(prov, Some(model.to_string())),
        });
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
