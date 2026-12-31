pub mod render;
pub mod state;

pub use state::{should_use_tui, TuiAction, TuiApp};

use crossterm::cursor::{Hide, Show};
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use jeo_bot_store::BotHome;
use jeo_bot_types::{TaskActivityEvent, TaskState};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::Once;
use std::time::{Duration, Instant};

static RAW_MODE_ACTIVE: AtomicBool = AtomicBool::new(false);
static PANIC_HOOK_ONCE: Once = Once::new();

pub fn restore_terminal_if_active() {
    if RAW_MODE_ACTIVE.swap(false, Ordering::SeqCst) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(stdout, LeaveAlternateScreen, Show);
        let _ = stdout.flush();
    }
}

fn install_panic_hook() {
    PANIC_HOOK_ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_terminal_if_active();
            prev(info);
        }));
    });
}

pub struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<io::Stdout>>,
}

impl TerminalGuard {
    pub fn enter() -> Result<Self, String> {
        install_panic_hook();
        enable_raw_mode().map_err(|e| format!("failed to enable raw mode: {e}"))?;
        RAW_MODE_ACTIVE.store(true, Ordering::SeqCst);

        let mut stdout = io::stdout();
        if let Err(err) = execute!(stdout, EnterAlternateScreen, Hide) {
            restore_terminal_if_active();
            return Err(format!("failed to enter alternate screen: {err}"));
        }

        let backend = CrosstermBackend::new(stdout);
        let terminal = match Terminal::new(backend) {
            Ok(term) => term,
            Err(err) => {
                restore_terminal_if_active();
                return Err(format!("failed to initialize terminal: {err}"));
            }
        };

        Ok(Self { terminal })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal_if_active();
    }
}

/// Poll `state.db` using a short WAL read and refresh `app.tasks` / `NeedsConfirm` /
/// `task_events` when `latest_task_event_id` advances past `last_seen_event_id`.
/// Never alters `app.input` or `app.cursor_chars`.
pub fn sync_external_db_events(
    home: &BotHome,
    app: &mut TuiApp,
    last_seen_event_id: &mut u64,
) -> Result<bool, String> {
    const MAX_BATCH: usize = 200;
    let (latest, events, tasks) = {
        let db = home.open_db().map_err(|e| e.to_string())?;
        let latest = db.latest_task_event_id().map_err(|e| e.to_string())?;
        if latest <= *last_seen_event_id {
            return Ok(false);
        }
        let events = db
            .list_all_task_events_since(*last_seen_event_id, MAX_BATCH)
            .map_err(|e| e.to_string())?;
        let mut tasks = db.list_tasks(None, None, 50).map_err(|e| e.to_string())?;
        let pending_confirms = db
            .list_tasks(None, Some(TaskState::NeedsConfirm), 64)
            .map_err(|e| e.to_string())?;
        for pc in pending_confirms {
            if !tasks.iter().any(|t| t.id == pc.id) {
                tasks.push(pc);
            }
        }
        (latest, events, tasks)
    };

    let prev_confirm_ids: std::collections::BTreeSet<u64> = app
        .tasks
        .iter()
        .filter(|t| t.state == TaskState::NeedsConfirm)
        .map(|t| t.id)
        .collect();
    let new_confirm_id = tasks
        .iter()
        .find(|t| t.state == TaskState::NeedsConfirm && !prev_confirm_ids.contains(&t.id))
        .map(|t| t.id);

    let event_count = events.len();
    let max_ev_id = events
        .iter()
        .map(|e| e.id)
        .max()
        .unwrap_or(*last_seen_event_id);
    app.replace_tasks(tasks);
    app.ingest_external_events(events);
    if let Some(id) = new_confirm_id {
        app.notice = Some(format!(
            "Task #{id} needs confirmation — /confirm {id} <n> or Up/Down + Enter"
        ));
    }
    *last_seen_event_id = if event_count < MAX_BATCH {
        latest.max(max_ev_id)
    } else {
        max_ev_id
    };
    Ok(true)
}

pub fn run_tui_loop<F>(
    app: &mut TuiApp,
    event_rx: Receiver<TaskActivityEvent>,
    mut on_action: F,
) -> Result<(), String>
where
    F: FnMut(TuiAction, &mut TuiApp) -> Result<(), String>,
{
    let mut guard = TerminalGuard::enter()?;
    let mut last_tick = Instant::now();
    let mut last_external_sync = Instant::now();
    let poll_timeout = Duration::from_millis(80);
    let tick_interval = Duration::from_millis(100);
    let external_sync_interval = Duration::from_millis(500);

    loop {
        while let Ok(ev) = event_rx.try_recv() {
            app.apply_event(ev);
        }

        if last_external_sync.elapsed() >= external_sync_interval {
            let _ = on_action(TuiAction::SyncExternal, app);
            last_external_sync = Instant::now();
        }

        guard
            .terminal
            .draw(|frame| render::draw(frame, app))
            .map_err(|e| format!("tui draw failed: {e}"))?;

        if app.should_quit {
            break;
        }

        if event::poll(poll_timeout).map_err(|e| format!("tui poll failed: {e}"))? {
            if let Event::Key(key) = event::read().map_err(|e| format!("tui read failed: {e}"))? {
                if key.kind == KeyEventKind::Release {
                    continue;
                }
                let actions = app.handle_key(key);
                for action in actions {
                    if let Err(err) = on_action(action, app) {
                        let safe = jeo_bot_policy::redact_secrets(&err)
                            .text
                            .replace(['\r', '\n'], " ");
                        app.notice = Some(format!("error: {safe}"));
                    }
                }
            }
        }

        if last_tick.elapsed() >= tick_interval {
            app.tick_spinner();
            last_tick = Instant::now();
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use jeo_bot_types::{
        ExecutionMode, RouterProfile, TaskEventRecord, TaskExecutionOptions, TaskRecord, TaskState,
        ThinkingLevel,
    };
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::text::Span;

    fn sample_task(id: u64, title: &str, state: TaskState) -> TaskRecord {
        TaskRecord {
            id,
            bot_slug: "secretary".to_string(),
            title: title.to_string(),
            prompt: format!("Prompt for {title}"),
            state,
            mode: "router:default".to_string(),
            dry_run: false,
            execution_options: TaskExecutionOptions::default(),
            provider: Some("anthropic".to_string()),
            model: Some("claude-sonnet-4".to_string()),
            requested_thinking: ThinkingLevel::Auto,
            effective_thinking: Some(ThinkingLevel::Medium),
            thinking_note: None,
            stage: "working".to_string(),
            route_summary: None,
            fallback_count: 0,
            latency_ms: Some(120),
            result_text: None,
            error_text: None,
            confirm_question: None,
            confirm_options: Vec::new(),
            confirm_choice_index: None,
            confirm_choice_label: None,
            parent_task_id: None,
            created_at: "2026-12-26T00:00:00Z".to_string(),
            started_at: Some("2026-12-26T00:00:01Z".to_string()),
            updated_at: "2026-12-26T00:00:02Z".to_string(),
            finished_at: None,
        }
    }

    fn render_to_string(app: &TuiApp, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).expect("test terminal");
        terminal
            .draw(|frame| render::draw(frame, app))
            .expect("draw succeeds");
        buffer_text(terminal.backend().buffer())
    }

    fn buffer_text(buf: &Buffer) -> String {
        let area = buf.area;
        let mut lines = Vec::with_capacity(area.height as usize);
        for y in area.top()..area.bottom() {
            let mut line = String::new();
            let mut x = area.left();
            while x < area.right() {
                let sym = buf[(x, y)].symbol();
                let w = Span::raw(sym).width().max(1) as u16;
                line.push_str(sym);
                x = x.saturating_add(w);
            }
            lines.push(line);
        }
        lines.join("\n")
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(ch: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL)
    }

    #[test]
    fn status_bar_renders_bot_mode_thinking_counts_and_memory() {
        let mut app = TuiApp::new(
            "secretary",
            true,
            ExecutionMode::Router {
                profile: RouterProfile::Coding,
            },
            ThinkingLevel::Medium,
            "session",
        );
        app.memory_core_lines = 42;
        app.memory_recall_count = 7;
        app.token_saved_pct = None;
        app.apply_event(TaskActivityEvent::Submitted(sample_task(
            1,
            "Build parser",
            TaskState::Running,
        )));
        app.apply_event(TaskActivityEvent::Submitted(sample_task(
            2,
            "Old check",
            TaskState::Done,
        )));

        let router_screen = render_to_string(&app, 120, 30);
        assert!(router_screen.contains("@secretary"));
        assert!(router_screen.contains("[dry-run]"));
        assert!(router_screen.contains("router:coding"));
        assert!(router_screen.contains("think:medium"));
        assert!(router_screen.contains("RUN:1 · CONFIRM:0 · DONE:1"));
        assert!(router_screen.contains("mem:42L/7R · saved:—"));

        app.token_saved_pct = Some(68);
        app.mode = ExecutionMode::Pinned {
            provider: "openai".to_string(),
            model: Some("gpt-4o".to_string()),
        };
        let pinned_screen = render_to_string(&app, 120, 30);
        assert!(pinned_screen.contains("pinned:openai/gpt-4o"));
        assert!(pinned_screen.contains("mem:42L/7R · saved:68%"));
    }

    #[test]
    fn background_task_updates_do_not_clobber_korean_input() {
        let mut app = TuiApp::new(
            "secretary",
            false,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "global",
        );

        for ch in "안녕하세요".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(app.input, "안녕하세요");
        assert_eq!(app.cursor_chars, 5);

        app.apply_event(TaskActivityEvent::Submitted(sample_task(
            10,
            "BG task",
            TaskState::Running,
        )));
        app.apply_event(TaskActivityEvent::Event(TaskEventRecord {
            id: 1,
            task_id: 10,
            event_kind: "stage".to_string(),
            stage: Some("tool".to_string()),
            message: "Scanning workspace".to_string(),
            payload_json: None,
            created_at: "2026-12-26T00:00:03Z".to_string(),
        }));
        let mut done = sample_task(10, "BG task", TaskState::Done);
        done.result_text = Some("Finished.".to_string());
        app.apply_event(TaskActivityEvent::Completed(done));

        assert_eq!(app.input, "안녕하세요");
        assert_eq!(app.cursor_chars, 5);

        let screen = render_to_string(&app, 120, 30);
        assert!(screen.contains("안녕하세요"));

        app.handle_key(key(KeyCode::Left));
        app.handle_key(key(KeyCode::Backspace));
        assert_eq!(app.input, "안녕하요");
        assert_eq!(app.cursor_chars, 3);
    }

    #[test]
    fn ctrl_m_model_picker_selects_router_coding_and_esc_dismisses() {
        let mut app = TuiApp::new(
            "secretary",
            false,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "global",
        );

        assert!(app.handle_key(ctrl('m')).is_empty());
        assert!(matches!(app.modal, state::ActiveModal::ModelPicker { .. }));
        assert!(app.handle_key(key(KeyCode::Esc)).is_empty());
        assert_eq!(app.modal, state::ActiveModal::None);

        app.handle_key(ctrl('m'));
        // RouterProfile::ALL order: Default (0), Fast (1), Coding (2)
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Down));
        let actions = app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            actions,
            vec![TuiAction::SetMode(ExecutionMode::Router {
                profile: RouterProfile::Coding,
            })]
        );
        assert_eq!(
            app.mode,
            ExecutionMode::Router {
                profile: RouterProfile::Coding,
            }
        );
        assert_eq!(app.modal, state::ActiveModal::None);
    }

    #[test]
    fn ctrl_t_thinking_picker_updates_status_bar_to_high() {
        let mut app = TuiApp::new(
            "secretary",
            false,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "global",
        );

        app.handle_key(ctrl('t'));
        assert!(matches!(
            app.modal,
            state::ActiveModal::ThinkingPicker { .. }
        ));
        // ThinkingLevel::ALL order: Auto (0), Off (1), Low (2), Medium (3), High (4), Max (5)
        for _ in 0..4 {
            app.handle_key(key(KeyCode::Down));
        }
        let actions = app.handle_key(key(KeyCode::Enter));
        assert_eq!(actions, vec![TuiAction::SetThinking(ThinkingLevel::High)]);
        assert_eq!(app.thinking, ThinkingLevel::High);
        assert_eq!(app.thinking_source, "session");

        let screen = render_to_string(&app, 120, 30);
        assert!(screen.contains("think:high"));
    }

    #[test]
    fn needs_confirm_binds_enter_to_exact_task_id_amid_parallel_tasks() {
        let mut app = TuiApp::new(
            "secretary",
            false,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "bot",
        );

        let mut confirm_task = sample_task(1, "Apply patch", TaskState::NeedsConfirm);
        confirm_task.confirm_question = Some("Approve write to src/lib.rs?".to_string());
        confirm_task.confirm_options = vec!["Approve once".to_string(), "Abort".to_string()];
        app.apply_event(TaskActivityEvent::NeedsConfirm(confirm_task));

        // Parallel task submitted afterwards must not steal selection from #1.
        app.apply_event(TaskActivityEvent::Submitted(sample_task(
            2,
            "Run audit",
            TaskState::Running,
        )));
        assert_eq!(app.selected_task().map(|t| t.id), Some(1));

        let screen = render_to_string(&app, 120, 30);
        assert!(screen.contains("Needs Confirm — Task #1"));
        assert!(screen.contains("1. Approve once"));
        assert!(screen.contains("2. Abort"));
        assert!(screen.contains("#2"));
        assert!(screen.contains("Run audit"));

        // Move focus Input -> Sidebar -> Main, select option 2 (index 1), confirm.
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.focus, state::FocusPane::Main);
        app.handle_key(key(KeyCode::Down));
        let actions = app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            actions,
            vec![TuiAction::ConfirmTask {
                task_id: 1,
                choice_index: 1,
            }]
        );
    }

    #[test]
    fn fallback_hop_renders_badge_in_sidebar_and_log_in_main_pane() {
        let mut app = TuiApp::new(
            "secretary",
            false,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "global",
        );
        let mut task = sample_task(7, "Summarize diff", TaskState::Running);
        task.fallback_count = 1;
        app.apply_event(TaskActivityEvent::Submitted(task));
        app.apply_event(TaskActivityEvent::Event(TaskEventRecord {
            id: 99,
            task_id: 7,
            event_kind: "fallback".to_string(),
            stage: Some("fallback".to_string()),
            message: "anthropic/sonnet -> openai/gpt-4o (rate limit)".to_string(),
            payload_json: None,
            created_at: "2026-12-26T00:00:05Z".to_string(),
        }));

        let screen = render_to_string(&app, 120, 30);
        assert!(screen.contains("↺1"));
        assert!(screen.contains("[fallback]"));
        assert!(screen.contains("anthropic/sonnet -> openai/gpt-4o (rate limit)"));
    }

    #[test]
    fn should_use_tui_matrix() {
        assert!(should_use_tui(true, true, false, false));
        assert!(!should_use_tui(false, true, false, false));
        assert!(!should_use_tui(true, false, false, false));
        assert!(!should_use_tui(true, true, true, false));
        assert!(!should_use_tui(true, true, false, true));
    }

    #[test]
    fn slash_confirm_wrong_id_rejects_without_emitting() {
        let mut app = TuiApp::new(
            "secretary",
            false,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "global",
        );
        let mut task = sample_task(42, "Deploy check", TaskState::NeedsConfirm);
        task.confirm_question = Some("Proceed?".to_string());
        task.confirm_options = vec!["Yes".to_string(), "No".to_string()];
        app.apply_event(TaskActivityEvent::NeedsConfirm(task));

        for ch in "/confirm 99 1".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        let actions = app.handle_key(key(KeyCode::Enter));
        assert!(actions.is_empty());
        assert!(app.input.is_empty());
        assert!(app.notice.as_deref().is_some_and(|n| n.contains("#99")));

        for ch in "/confirm 42 9".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        assert!(app.handle_key(key(KeyCode::Enter)).is_empty());

        for ch in "/confirm 42 1".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        let ok_actions = app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            ok_actions,
            vec![TuiAction::ConfirmTask {
                task_id: 42,
                choice_index: 0,
            }]
        );
    }

    #[test]
    fn sanitize_terminal_text_strips_osc_csi_and_control_bytes() {
        let evil = "ok\x1b]52;c;ZXZpbA==\x07 \x1b[2Jclean\x1b[31m!\x1b[0m";
        let sanitized = render::sanitize_terminal_text(evil);
        assert_eq!(sanitized, "ok clean!");
        assert!(!sanitized.contains('\x1b'));
        assert!(!sanitized.contains('\x07'));

        let mut app = TuiApp::new(
            "secretary".to_string(),
            true,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "global".to_string(),
        );
        let mut t = sample_task(1, "t\x1b]52;c;bad\x07itle", TaskState::Done);
        t.result_text = Some("hi \x1b[2Jworld".to_string());
        app.replace_tasks(vec![t]);
        let rendered = render_to_string(&app, 100, 24);
        assert!(rendered.contains("title"));
        assert!(rendered.contains("hi world"));
        assert!(!rendered.contains("ZXZpbA"));
        assert!(!rendered.contains('\x1b'));
    }

    #[test]
    fn model_slash_command_does_not_optimistically_mutate_mode() {
        let mut app = TuiApp::new(
            "secretary".to_string(),
            true,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "global".to_string(),
        );
        for ch in "/model pinned:bogus/m1".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        let actions = app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            actions,
            vec![TuiAction::SetMode(ExecutionMode::pinned(
                "bogus",
                Some("m1".to_string())
            ))]
        );
        // Caller validates provider before updating `app.mode`.
        assert_eq!(
            app.mode,
            ExecutionMode::Router {
                profile: RouterProfile::Default
            }
        );
    }

    #[test]
    fn m6_sync_external_db_events_refreshes_tasks_and_preserves_input() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-tui-m6-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(base.join("home"));
        home.init().unwrap();

        let mut app = TuiApp::new(
            "secretary".to_string(),
            true,
            ExecutionMode::Auto,
            ThinkingLevel::Auto,
            "global".to_string(),
        );
        app.input = "in-progress".to_string();
        app.cursor_chars = 11;

        let mut last_seen = 0u64;
        assert!(!sync_external_db_events(&home, &mut app, &mut last_seen).unwrap());
        assert_eq!(last_seen, 0);

        // Simulate external Web UI inserting a queued task and a NeedsConfirm task.
        let db = home.open_db().unwrap();
        let q = db
            .create_task(jeo_bot_store::NewTaskInput {
                bot_slug: "secretary".to_string(),
                title: "web queued".to_string(),
                prompt: "from web".to_string(),
                mode: "auto".to_string(),
                requested_thinking: ThinkingLevel::Auto,
                parent_task_id: None,
                execution_options: TaskExecutionOptions::default(),
            })
            .unwrap();
        let nc = db
            .create_task_needing_confirm(
                jeo_bot_store::NewTaskInput {
                    bot_slug: "secretary".to_string(),
                    title: "web confirm".to_string(),
                    prompt: "confirm from web".to_string(),
                    mode: "auto".to_string(),
                    requested_thinking: ThinkingLevel::Auto,
                    parent_task_id: None,
                    execution_options: TaskExecutionOptions::default(),
                },
                "Proceed?",
                &["Proceed".to_string(), "Cancel".to_string()],
            )
            .unwrap();
        drop(db);

        assert!(sync_external_db_events(&home, &mut app, &mut last_seen).unwrap());
        assert!(last_seen > 0);
        assert!(app.tasks.iter().any(|t| t.id == q.id));
        assert!(app
            .tasks
            .iter()
            .any(|t| t.id == nc.id && t.state == TaskState::NeedsConfirm));
        assert_eq!(app.counts.needs_confirm, 1);
        assert!(app.task_events.contains_key(&q.id));
        assert!(app.task_events.contains_key(&nc.id));
        assert_eq!(app.input, "in-progress");
        assert_eq!(app.cursor_chars, 11);

        let ev_count_before: usize = app.task_events.values().map(Vec::len).sum();
        assert!(!sync_external_db_events(&home, &mut app, &mut last_seen).unwrap());
        let ev_count_after: usize = app.task_events.values().map(Vec::len).sum();
        assert_eq!(ev_count_before, ev_count_after);
        assert_eq!(app.input, "in-progress");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn phase2_tui_agents_mode_role_code_and_80col_width_safety() {
        use jeo_bot_types::{
            AgentAuthStatus, AgentModelInfo, AgentRole, AuthSource, CliAgentKind,
            LoginRouterSnapshot, ModelSource,
        };

        let mut app = TuiApp::new(
            "coder",
            false,
            ExecutionMode::Router {
                profile: RouterProfile::Coding,
            },
            ThinkingLevel::Medium,
            "session",
        );

        let snap = LoginRouterSnapshot {
            checked_at: "2026-12-27T00:00:00Z".to_string(),
            orca_available: true,
            orca_error: None,
            agents: vec![
                AgentAuthStatus {
                    agent: CliAgentKind::Agy,
                    display_name: "Antigravity CLI".to_string(),
                    installed: true,
                    version: Some("1.6.4".to_string()),
                    logged_in: true,
                    cli_session_logged_in: true,
                    auth_source: AuthSource::CliSession,
                    auth_method: Some("oauth".to_string()),
                    account_label: Some("a***@example.test".to_string()),
                    default_model: Some("gemini-4-neon-high".to_string()),
                    models: vec![AgentModelInfo {
                        agent: CliAgentKind::Agy,
                        id: "gemini-4-neon-high".to_string(),
                        display_name: "Gemini Neon (High)".to_string(),
                        source: ModelSource::Discovered,
                        available: true,
                        is_default: true,
                        roles: vec![AgentRole::Chat, AgentRole::Coding],
                        supports_thinking: true,
                        locked_reason: None,
                    }],
                    orca_accounts: Vec::new(),
                    orca_active_account: None,
                    orca_selection_applies_to_direct_cli: false,
                    managed_accounts: Vec::new(),
                    active_managed_account: None,
                    auth_note: None,
                    remediation: None,
                    supports_chat: true,
                    supports_coding: true,
                    supports_model_discovery: true,
                    is_acp: false,
                    auto_switch_eligible: true,
                    capabilities: CliAgentKind::Agy.session_capabilities(),
                },
                AgentAuthStatus {
                    agent: jeo_bot_types::CliAgentKind::Claude,
                    display_name: "Claude Code CLI".to_string(),
                    installed: true,
                    version: Some("2.1.0".to_string()),
                    logged_in: false,
                    cli_session_logged_in: false,
                    auth_source: AuthSource::None,
                    auth_method: None,
                    account_label: None,
                    default_model: None,
                    models: vec![AgentModelInfo {
                        agent: jeo_bot_types::CliAgentKind::Claude,
                        id: "sonnet".to_string(),
                        display_name: "Claude Sonnet".to_string(),
                        source: ModelSource::Catalog,
                        available: false,
                        is_default: false,
                        roles: vec![AgentRole::Chat, AgentRole::Coding],
                        supports_thinking: true,
                        locked_reason: Some("signed out".to_string()),
                    }],
                    orca_accounts: Vec::new(),
                    orca_active_account: None,
                    orca_selection_applies_to_direct_cli: false,
                    managed_accounts: Vec::new(),
                    active_managed_account: None,
                    auth_note: None,
                    remediation: Some("run jeo-bot auth login claude".to_string()),
                    supports_chat: true,
                    supports_coding: true,
                    supports_model_discovery: false,
                    is_acp: false,
                    auto_switch_eligible: true,
                    capabilities: CliAgentKind::Claude.session_capabilities(),
                },
            ],
            logged_in_agents: vec![CliAgentKind::Agy],
            total_available_models: 1,
        };

        app.apply_agents_snapshot(snap);
        assert!(app
            .model_choices
            .iter()
            .any(|c| c.label == "agent:agy/gemini-4-neon-high" && c.detail.contains("discovered")));
        assert!(!app.model_choices.iter().any(|c| c.label.contains("claude")));

        // /agents & /agents refresh
        for (cmd, want_refresh) in [("/agents", false), ("/agents refresh", true)] {
            app.input = cmd.to_string();
            app.cursor_chars = cmd.chars().count();
            assert_eq!(
                app.handle_key(key(KeyCode::Enter)),
                vec![TuiAction::ShowAgents {
                    refresh: want_refresh
                }]
            );
        }

        // /mode alias switches to logged-in agent model
        app.input = "/mode agent:agy/gemini-4-neon-high".to_string();
        app.cursor_chars = app.input.chars().count();
        let mode_actions = app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            mode_actions,
            vec![TuiAction::SetMode(ExecutionMode::agent(
                CliAgentKind::Agy,
                Some("gemini-4-neon-high".to_string())
            ))]
        );
        app.mode = ExecutionMode::agent(CliAgentKind::Agy, Some("gemini-4-neon-high".to_string()));

        // /code submits coding prompt directly
        app.input = "/code add unit tests".to_string();
        app.cursor_chars = app.input.chars().count();
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![TuiAction::SubmitCodingPrompt {
                prompt: "add unit tests".to_string()
            }]
        );

        // /role coding toggles plain input to SubmitCodingPrompt
        app.input = "/role coding".to_string();
        app.cursor_chars = app.input.chars().count();
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![TuiAction::SetRole(AgentRole::Coding)]
        );
        assert_eq!(app.role, AgentRole::Coding);
        app.input = "fix lint error".to_string();
        app.cursor_chars = app.input.chars().count();
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![TuiAction::SubmitCodingPrompt {
                prompt: "fix lint error".to_string()
            }]
        );

        // 80-column render safety for header and model picker modal
        let screen80 = render_to_string(&app, 80, 24);
        assert!(screen80.contains("@coder"), "{screen80}");
        assert!(screen80.contains("[code]"), "{screen80}");
        assert!(screen80.contains("think:medium"), "{screen80}");
        for line in screen80.lines() {
            assert!(
                Span::raw(line).width() <= 80,
                "80-col line overflow: {line:?}"
            );
        }

        app.open_model_picker();
        let picker80 = render_to_string(&app, 80, 24);
        assert!(picker80.contains("agent:agy/"), "{picker80}");
        for line in picker80.lines() {
            assert!(
                Span::raw(line).width() <= 80,
                "80-col picker overflow: {line:?}"
            );
        }
    }

    #[test]
    fn phase3_six_view_parity_korean_masking_and_two_step_ontology_rollback() {
        let mut app = TuiApp::new(
            "secretary",
            true,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "global",
        );
        let mut t = sample_task(1, "Inspect patch", TaskState::Done);
        t.result_text = Some("Leak test alice@example.test /Users/alice/secret/repo".into());
        app.replace_tasks(vec![t]);

        let ov = jeo_bot_bots::EvolveOverview {
            bot: Some("secretary".into()),
            jev: jeo_bot_bots::JevOverviewView {
                mode: "advisory".into(),
                op_modes: std::collections::BTreeMap::new(),
                backend: "local_qev_gateway".into(),
                backend_url: Some("http://127.0.0.1:8017".into()),
                backend_model: None,
                api_key_env: None,
                backend_configs: std::collections::BTreeMap::new(),
                review_on_error: "pass".into(),
                fallback_backends: Vec::new(),
                qev_gateway_url: "http://127.0.0.1:8017".into(),
                bge_embed_url: "http://127.0.0.1:18018".into(),
                bge_reranker_url: "http://127.0.0.1:18019".into(),
                config_error: None,
                bulkhead_in_flight: false,
                bulkhead_high_waiters: 0,
                bulkhead_wait_cap_ms: 500,
                cache_entries: 1,
                breakers: Vec::new(),
                recent_decisions: Vec::new(),
                receipt_entries: Vec::new(),
                shadow_report: jeo_bot_kg::JevShadowReport {
                    total_rows: 0,
                    agreements: 0,
                    agreement_rate: 0.0,
                    avg_baseline_latency_ms: 0.0,
                    avg_jev_latency_ms: 0.0,
                    avg_confidence: 0.0,
                    by_op: std::collections::BTreeMap::new(),
                },
                recent_shadow: Vec::new(),
                rtk: jeo_bot_bots::RtkCompressionSummary {
                    total_runs: 3,
                    total_original_bytes: 1000,
                    total_compressed_bytes: 400,
                    total_omitted_bytes: 600,
                    estimated_tokens_saved: 150,
                    savings_percent: 60,
                    recent_recalls: Vec::new(),
                },
                p2_eval: jeo_bot_jev::IdleP2EvalSnapshot {
                    active_interactive_turns: 0,
                    bulkhead_in_flight: false,
                    bulkhead_high_waiters: 0,
                    completed: 2,
                    yielded_busy: 1,
                    deferred: 0,
                },
            },
            ontology: jeo_bot_bots::OntologyOverviewView {
                kg_storage: jeo_bot_bots::KgStorageSummary {
                    exists: true,
                    schema_version: 1,
                    db_bytes: 4096,
                    wal_bytes: 0,
                    total_bytes: 4096,
                    max_bytes: 256 * 1024 * 1024,
                    page_size: 4096,
                    page_count: 1,
                    max_page_count: 65536,
                    usage_percent: 0.1,
                    pending_wal_scrub: false,
                },
                bot_slug: Some("secretary".into()),
                drift: jeo_bot_kg::OntologyDriftOverview {
                    bot_slug: "secretary".into(),
                    active_types: 5,
                    candidate_types: 1,
                    active_predicates: 4,
                    entities: 10,
                    relations: 12,
                    latest_version: Some(2),
                    latest_schema_hash: Some("abc".into()),
                    drift_score: 0.1,
                    reclassified_ratio: 0.0,
                    drift_threshold: 0.35,
                    drift_halted: false,
                    violations: Vec::new(),
                    snapshots: vec![
                        jeo_bot_kg::OntologySnapshotSummary {
                            version: 2,
                            label: "v2-head".into(),
                            parent_version: Some(1),
                            schema_hash: "h2".into(),
                            type_count: 5,
                            predicate_count: 4,
                            drift_score: 0.1,
                            conservative_verdict: "ok".into(),
                            created_by: "bot".into(),
                            created_at: "2026-01-01T00:00:00Z".into(),
                        },
                        jeo_bot_kg::OntologySnapshotSummary {
                            version: 1,
                            label: "v1-base".into(),
                            parent_version: None,
                            schema_hash: "h1".into(),
                            type_count: 4,
                            predicate_count: 3,
                            drift_score: 0.0,
                            conservative_verdict: "ok".into(),
                            created_by: "bot".into(),
                            created_at: "2026-01-01T00:00:00Z".into(),
                        },
                    ],
                },
            },
            skills: jeo_bot_bots::SkillsOverviewView {
                pending_confirm: Vec::new(),
                quarantined: Vec::new(),
                all_skills: Vec::new(),
            },
            cua: jeo_bot_bots::CuaStatusView {
                enabled: false,
                allowed_actions: Vec::new(),
                max_actions_per_min: 10,
                max_steps: 20,
                max_repeats: 3,
                require_jev_p0_enforce: true,
                require_hitl_for_sensitive: true,
                config_error: None,
                evaluated_count: 0,
                receipt_count: 0,
                receipt_coverage_pct: None,
                allowed_count: 0,
                denied_count: 0,
                needs_confirm_count: 0,
                recent_receipts: Vec::new(),
                recent_denials: Vec::new(),
            },
            rattle_compiler_executed: false,
        };
        app.evolve_overview = Some(ov);

        // Privacy masking in View 1
        let s1 = render_to_string(&app, 120, 36);
        assert!(!s1.contains("alice@example.test"), "{s1}");
        assert!(s1.contains("a***@example.test"), "{s1}");
        assert!(!s1.contains("/Users/alice/"), "{s1}");

        // Switch through all 6 views in Korean at 80x24 and 120x36 without panics/overflow
        app.input = "/lang ko".into();
        app.cursor_chars = app.input.chars().count();
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.lang, state::TuiLang::Ko);

        for view in state::TuiView::ALL {
            app.switch_view(view);
            let s80 = render_to_string(&app, 80, 24);
            let s120 = render_to_string(&app, 120, 36);
            assert!(!s80.is_empty() && !s120.is_empty());
        }

        // Two-step rollback in Ontology view: first 'r' arms only; 'y' emits RollbackOntology!
        app.switch_view(state::TuiView::Ontology);
        let first = app.handle_key(key(KeyCode::Char('r')));
        assert!(
            first.is_empty(),
            "1st 'r' must not roll back immediately: {first:?}"
        );
        assert_eq!(app.pending_rollback_version, Some(2));
        let confirm = app.handle_key(key(KeyCode::Char('y')));
        assert_eq!(
            confirm,
            vec![TuiAction::RollbackOntology { target_version: 2 }]
        );
        assert_eq!(app.pending_rollback_version, None);

        // /account select slash command (return focus to Input first)
        app.focus = state::FocusPane::Input;
        app.input = "/account select claude work".into();
        app.cursor_chars = app.input.chars().count();
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![TuiAction::SelectManagedAccount {
                agent: jeo_bot_types::CliAgentKind::Claude,
                account: "work".into(),
            }]
        );
    }

    #[test]
    fn pass5_m4_filtered_tasks_never_act_on_hidden_task() {
        let mut app = TuiApp::new(
            "sec",
            true,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "global",
        );
        let mut t3 = sample_task(3, "Hidden confirm", TaskState::NeedsConfirm);
        t3.confirm_question = Some("Approve hidden write?".into());
        t3.confirm_options = vec!["Proceed".into(), "Dry-run".into(), "Cancel".into()];
        let t5 = sample_task(5, "Visible running", TaskState::Running);
        app.replace_tasks(vec![t3, t5]);
        app.switch_view(state::TuiView::Tasks);

        // Cycle filter: All -> NeedsConfirm -> Running
        app.handle_key(key(KeyCode::Char('f')));
        assert_eq!(app.task_filter, state::TaskFilter::NeedsConfirm);
        app.handle_key(key(KeyCode::Char('f')));
        assert_eq!(app.task_filter, state::TaskFilter::Running);
        assert_eq!(app.selected_task().map(|t| t.id), Some(5));

        let screen = render_to_string(&app, 100, 24);
        assert!(screen.contains("#5"), "{screen}");
        assert!(
            !screen.contains("Hidden confirm"),
            "hidden task must not render: {screen}"
        );

        // Pressing '1' must NEVER confirm hidden NeedsConfirm task #3!
        assert!(app.handle_key(key(KeyCode::Char('1'))).is_empty());
        // Pressing 'x' must cancel visible #5, NOT hidden #3!
        assert_eq!(
            app.handle_key(key(KeyCode::Char('x'))),
            vec![TuiAction::CancelTask { task_id: 5 }]
        );

        // Empty filter (Done): both '1' and 'x' return empty.
        app.handle_key(key(KeyCode::Char('f')));
        assert_eq!(app.task_filter, state::TaskFilter::Done);
        assert_eq!(app.selected_task(), None);
        assert!(app.handle_key(key(KeyCode::Char('1'))).is_empty());
        assert!(app.handle_key(key(KeyCode::Char('x'))).is_empty());
    }

    #[test]
    fn pass5_l6_l7_l8_masking_korean_80col_tabs_and_list_scrolling() {
        let mut app = TuiApp::new(
            "sec",
            true,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "global",
        );
        // L6: title, thinking_note, and event log must mask emails, /Users/ paths, and sk-ant- tokens.
        let mut t = sample_task(
            1,
            "Task alice@example.test /Users/alice/secret/file.rs sk-ant-api03-TESTSECRET1234567890",
            TaskState::Running,
        );
        t.thinking_note = Some(
            "note bob@example.test /Users/bob/proj/a.rs sk-ant-api03-NOTESECRET1234567890".into(),
        );
        app.replace_tasks(vec![t]);
        app.ingest_external_events(vec![TaskEventRecord {
            id: 1,
            task_id: 1,
            event_kind: "progress".into(),
            stage: Some("running".into()),
            message: "ev ops@example.test /Users/ops/dir/x.rs sk-ant-api03-EVSECRET1234567890"
                .into(),
            payload_json: None,
            created_at: "2026-01-01T00:00:00Z".into(),
        }]);
        let s_l6 = render_to_string(&app, 120, 36);
        for leaked in [
            "alice@example.test",
            "bob@example.test",
            "ops@example.test",
            "/Users/alice/",
            "/Users/bob/",
            "/Users/ops/",
            "TESTSECRET1234567890",
            "NOTESECRET1234567890",
            "EVSECRET1234567890",
        ] {
            assert!(
                !s_l6.contains(leaked),
                "raw PII/secret leaked ({leaked}): {s_l6}"
            );
        }

        // L7: Korean at 80x24 shows all 6 tabs [1]..[6] and full Tasks hint without truncation.
        app.lang = state::TuiLang::Ko;
        app.switch_view(state::TuiView::Tasks);
        let s80_ko = render_to_string(&app, 80, 24);
        for marker in ["[1]", "[2]", "[3]", "[4]", "[5]", "[6]", "[r]갱신"] {
            assert!(
                s80_ko.contains(marker),
                "missing '{marker}' in 80x24 KO screen:\n{s80_ko}"
            );
        }

        // L8: Vertical scroll keeps the last selected row visible in Skills, Ontology, and Agents views.
        let pending_skills: Vec<jeo_bot_bots::SkillHitlCard> = (0..15)
            .map(|i| jeo_bot_bots::SkillHitlCard {
                record: jeo_bot_kg::SkillRegistryRecord {
                    id: format!("id-{i}"),
                    bot_slug: "sec".into(),
                    name: format!("skill-{i:02}"),
                    description: "desc".into(),
                    state: "pending_confirm".into(),
                    confirm_intent: "promote".into(),
                    origin: "auto".into(),
                    protection_class: "standard".into(),
                    is_protected: false,
                    has_live_refs: false,
                    revision: 1,
                    content_sha256: "abc".into(),
                    quarantine_batch_id: None,
                    quarantined_at: None,
                    total_succeeded: 1,
                    quality_failed: 0,
                    infra_failed: 0,
                    decayed_score_milli: 900,
                },
                inspection: jeo_bot_kg::SkillDiskInspection {
                    on_disk_present: true,
                    on_disk_sha256: Some("abc".into()),
                    declarative_only: true,
                    lint_findings: Vec::new(),
                },
                eval: None,
                quarantine_grace_days_elapsed: 0,
                quarantine_grace_min_days: 7,
                can_approve_promote: true,
                can_approve_retire: false,
            })
            .collect();
        let snaps: Vec<jeo_bot_kg::OntologySnapshotSummary> = (1..=15)
            .map(|v| jeo_bot_kg::OntologySnapshotSummary {
                version: v,
                label: format!("snap-{v}"),
                parent_version: if v > 1 { Some(v - 1) } else { None },
                schema_hash: format!("h{v}"),
                type_count: 1,
                predicate_count: 1,
                drift_score: 0.05,
                conservative_verdict: "ok".into(),
                created_by: "bot".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
            })
            .collect();
        app.evolve_overview = Some(jeo_bot_bots::EvolveOverview {
            bot: Some("sec".into()),
            jev: jeo_bot_bots::JevOverviewView {
                mode: "off".into(),
                op_modes: std::collections::BTreeMap::new(),
                backend: "offline_fallback".into(),
                backend_url: None,
                backend_model: None,
                api_key_env: None,
                backend_configs: std::collections::BTreeMap::new(),
                review_on_error: "pass".into(),
                fallback_backends: Vec::new(),
                qev_gateway_url: "http://127.0.0.1:8017".into(),
                bge_embed_url: "http://127.0.0.1:18018".into(),
                bge_reranker_url: "http://127.0.0.1:18019".into(),
                config_error: None,
                bulkhead_in_flight: false,
                bulkhead_high_waiters: 0,
                bulkhead_wait_cap_ms: 500,
                cache_entries: 0,
                breakers: Vec::new(),
                recent_decisions: Vec::new(),
                receipt_entries: Vec::new(),
                shadow_report: jeo_bot_kg::JevShadowReport {
                    total_rows: 0,
                    agreements: 0,
                    agreement_rate: 0.0,
                    avg_baseline_latency_ms: 0.0,
                    avg_jev_latency_ms: 0.0,
                    avg_confidence: 0.0,
                    by_op: std::collections::BTreeMap::new(),
                },
                recent_shadow: Vec::new(),
                rtk: jeo_bot_bots::RtkCompressionSummary {
                    total_runs: 0,
                    total_original_bytes: 0,
                    total_compressed_bytes: 0,
                    total_omitted_bytes: 0,
                    estimated_tokens_saved: 0,
                    savings_percent: 0,
                    recent_recalls: Vec::new(),
                },
                p2_eval: jeo_bot_jev::IdleP2EvalSnapshot {
                    active_interactive_turns: 0,
                    bulkhead_in_flight: false,
                    bulkhead_high_waiters: 0,
                    completed: 0,
                    yielded_busy: 0,
                    deferred: 0,
                },
            },
            ontology: jeo_bot_bots::OntologyOverviewView {
                kg_storage: jeo_bot_bots::KgStorageSummary {
                    exists: true,
                    schema_version: 1,
                    db_bytes: 4096,
                    wal_bytes: 0,
                    total_bytes: 4096,
                    max_bytes: 256 * 1024 * 1024,
                    page_size: 4096,
                    page_count: 1,
                    max_page_count: 65536,
                    usage_percent: 0.1,
                    pending_wal_scrub: false,
                },
                bot_slug: Some("sec".into()),
                drift: jeo_bot_kg::OntologyDriftOverview {
                    bot_slug: "sec".into(),
                    active_types: 1,
                    candidate_types: 0,
                    active_predicates: 1,
                    entities: 1,
                    relations: 0,
                    latest_version: Some(15),
                    latest_schema_hash: Some("h15".into()),
                    drift_score: 0.05,
                    reclassified_ratio: 0.0,
                    drift_threshold: 0.35,
                    drift_halted: false,
                    violations: Vec::new(),
                    snapshots: snaps,
                },
            },
            skills: jeo_bot_bots::SkillsOverviewView {
                pending_confirm: pending_skills,
                quarantined: Vec::new(),
                all_skills: Vec::new(),
            },
            cua: jeo_bot_bots::CuaStatusView {
                enabled: false,
                allowed_actions: Vec::new(),
                max_actions_per_min: 10,
                max_steps: 20,
                max_repeats: 3,
                require_jev_p0_enforce: true,
                require_hitl_for_sensitive: true,
                config_error: None,
                evaluated_count: 0,
                receipt_count: 0,
                receipt_coverage_pct: None,
                allowed_count: 0,
                denied_count: 0,
                needs_confirm_count: 0,
                recent_receipts: Vec::new(),
                recent_denials: Vec::new(),
            },
            rattle_compiler_executed: false,
        });
        let agents: Vec<jeo_bot_types::AgentAuthStatus> = jeo_bot_types::CliAgentKind::ALL
            .iter()
            .copied()
            .map(|kind| jeo_bot_types::AgentAuthStatus {
                agent: kind,
                display_name: kind.display_name().to_string(),
                installed: true,
                version: Some("1.0".into()),
                logged_in: false,
                cli_session_logged_in: false,
                auth_source: jeo_bot_types::AuthSource::None,
                auth_method: None,
                account_label: None,
                default_model: None,
                models: Vec::new(),
                orca_accounts: Vec::new(),
                orca_active_account: None,
                orca_selection_applies_to_direct_cli: false,
                managed_accounts: Vec::new(),
                active_managed_account: None,
                auth_note: None,
                remediation: None,
                supports_chat: true,
                supports_coding: true,
                supports_model_discovery: false,
                is_acp: kind.is_acp(),
                auto_switch_eligible: kind.supports_auto_switch(),
                capabilities: kind.session_capabilities(),
            })
            .collect();
        app.agents_snapshot = Some(jeo_bot_types::LoginRouterSnapshot {
            checked_at: "2026-01-01T00:00:00Z".into(),
            orca_available: false,
            orca_error: None,
            agents,
            logged_in_agents: Vec::new(),
            total_available_models: 0,
        });

        app.lang = state::TuiLang::En;
        app.switch_view(state::TuiView::Skills);
        app.skill_cursor = 14;
        let s_skills = render_to_string(&app, 80, 14);
        assert!(
            s_skills.contains("skill-14"),
            "skills scroll failed:\n{s_skills}"
        );

        app.switch_view(state::TuiView::Ontology);
        app.ontology_cursor = 14;
        let s_onto = render_to_string(&app, 80, 14);
        assert!(s_onto.contains("v15"), "ontology scroll failed:\n{s_onto}");

        app.switch_view(state::TuiView::AgentsJev);
        app.agent_cursor = 6;
        let s_agents = render_to_string(&app, 80, 14);
        assert!(s_agents.contains("pi"), "agents scroll failed:\n{s_agents}");
    }

    #[test]
    fn tui_provider_slash_command_and_view5_unified_oauth_api_local_tags() {
        let mut app = TuiApp::new(
            "secretary",
            true,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "global",
        );

        let snap = jeo_bot_types::LoginRouterSnapshot {
            checked_at: "2026-12-28T00:00:00Z".into(),
            orca_available: false,
            orca_error: None,
            agents: vec![jeo_bot_types::AgentAuthStatus {
                agent: jeo_bot_types::CliAgentKind::Agy,
                display_name: "Antigravity CLI".into(),
                installed: true,
                version: Some("1.0".into()),
                logged_in: true,
                cli_session_logged_in: true,
                auth_source: jeo_bot_types::AuthSource::CliSession,
                auth_method: Some("oauth".into()),
                account_label: None,
                default_model: Some("gemini-4-neon-high".into()),
                models: vec![jeo_bot_types::AgentModelInfo {
                    agent: jeo_bot_types::CliAgentKind::Agy,
                    id: "gemini-4-neon-high".into(),
                    display_name: "Gemini Neon".into(),
                    source: jeo_bot_types::ModelSource::Discovered,
                    available: true,
                    is_default: true,
                    roles: vec![jeo_bot_types::AgentRole::Chat],
                    supports_thinking: true,
                    locked_reason: None,
                }],
                orca_accounts: Vec::new(),
                orca_active_account: None,
                orca_selection_applies_to_direct_cli: false,
                managed_accounts: Vec::new(),
                active_managed_account: None,
                auth_note: None,
                remediation: None,
                supports_chat: true,
                supports_coding: true,
                supports_model_discovery: true,
                is_acp: false,
                auto_switch_eligible: true,
                capabilities: jeo_bot_types::CliAgentKind::Agy.session_capabilities(),
            }],
            logged_in_agents: vec![jeo_bot_types::CliAgentKind::Agy],
            total_available_models: 1,
        };
        let api_providers = vec![
            jeo_bot_types::ApiProviderStatus {
                provider: "openai".into(),
                display_name: "OpenAI API".into(),
                kind: "api".into(),
                configured: true,
                auth_source: "stored_key".into(),
                has_stored_key: true,
                api_key_env: None,
                env_key_present: false,
                base_url: None,
                default_base_url: "https://api.openai.com/v1".into(),
                default_model: "gpt-custom-tui".into(),
                enabled: true,
                available: true,
                availability_reason: Some("stored key".into()),
                models: vec!["gpt-custom-tui".into()],
                updated_at: None,
                allow_local: false,
                key_origin_bound: true,
            },
            jeo_bot_types::ApiProviderStatus {
                provider: "ollama".into(),
                display_name: "Ollama (Local)".into(),
                kind: "local".into(),
                configured: true,
                auth_source: "local".into(),
                has_stored_key: false,
                api_key_env: None,
                env_key_present: false,
                base_url: Some("http://127.0.0.1:11434".into()),
                default_base_url: "http://127.0.0.1:11434".into(),
                default_model: "llama3.2".into(),
                enabled: true,
                available: true,
                availability_reason: Some("reachable".into()),
                models: vec!["llama3.2".into()],
                updated_at: None,
                allow_local: true,
                key_origin_bound: false,
            },
        ];

        app.apply_providers_snapshot(snap, api_providers, None);
        assert!(app
            .model_choices
            .iter()
            .any(|c| c.detail.contains("[OAuth]")));
        assert!(app
            .model_choices
            .iter()
            .any(|c| c.detail.contains("[API]") && c.label.contains("gpt-custom-tui")));
        assert!(app
            .model_choices
            .iter()
            .any(|c| c.detail.contains("[Local]") && c.label.contains("ollama/llama3.2")));

        // /provider switches to View 5 and emits ShowProviders
        for ch in "/provider".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        let actions = app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.active_view, state::TuiView::AgentsJev);
        assert!(actions.contains(&TuiAction::ShowProviders { refresh: false }));

        // /provider select openai gpt-custom-tui (return focus to Input after /provider switched to View 5)
        app.handle_key(key(KeyCode::Esc));
        for ch in "/provider select openai gpt-custom-tui".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        let sel_actions = app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            sel_actions,
            vec![TuiAction::SelectProvider {
                provider: "openai".into(),
                model: Some("gpt-custom-tui".into()),
            }]
        );

        // /model openai falls back to SelectProvider
        for ch in "/model openai".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        let m_actions = app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            m_actions,
            vec![TuiAction::SelectProvider {
                provider: "openai".into(),
                model: None,
            }]
        );

        // View 5 renders [OAuth], [API], and [Local] cleanly at 80x24
        let screen = render_to_string(&app, 80, 24);
        assert!(screen.contains("[OAuth]"), "missing [OAuth]:\n{screen}");
        assert!(screen.contains("[API]"), "missing [API]:\n{screen}");
        assert!(screen.contains("[Local]"), "missing [Local]:\n{screen}");
        assert!(
            screen.contains("gpt-custom-tui"),
            "missing model:\n{screen}"
        );
        assert!(
            !screen.contains("/provider set"),
            "must not advertise unimplemented /provider set:\n{screen}"
        );
        assert!(
            screen.contains("jeo-bot provider set"),
            "must show CLI hint:\n{screen}"
        );
    }

    #[test]
    fn tui_view5_scrolls_all_7_oauth_and_5_api_local_rows_at_80x24_and_110x30() {
        let mut app = TuiApp::new(
            "sec",
            true,
            ExecutionMode::Auto,
            ThinkingLevel::Auto,
            "global",
        );
        let agents: Vec<jeo_bot_types::AgentAuthStatus> = jeo_bot_types::CliAgentKind::ALL
            .iter()
            .copied()
            .map(|agent| jeo_bot_types::AgentAuthStatus {
                agent,
                display_name: agent.display_name().into(),
                installed: true,
                version: Some("1.0.0".into()),
                logged_in: true,
                cli_session_logged_in: true,
                auth_source: jeo_bot_types::AuthSource::CliSession,
                auth_method: Some("oauth".into()),
                account_label: None,
                default_model: Some("default-m".into()),
                models: vec![jeo_bot_types::AgentModelInfo {
                    agent,
                    id: "default-m".into(),
                    display_name: "Default".into(),
                    source: jeo_bot_types::ModelSource::Catalog,
                    available: true,
                    is_default: true,
                    roles: vec![jeo_bot_types::AgentRole::Chat],
                    supports_thinking: false,
                    locked_reason: None,
                }],
                orca_accounts: Vec::new(),
                orca_active_account: None,
                orca_selection_applies_to_direct_cli: false,
                managed_accounts: Vec::new(),
                active_managed_account: None,
                auth_note: None,
                remediation: None,
                supports_chat: agent != jeo_bot_types::CliAgentKind::OpenCode,
                supports_coding: true,
                supports_model_discovery: false,
                is_acp: agent.is_acp(),
                auto_switch_eligible: agent.supports_auto_switch(),
                capabilities: agent.session_capabilities(),
            })
            .collect();
        let snap = jeo_bot_types::LoginRouterSnapshot {
            checked_at: "2026-12-28T00:00:00Z".into(),
            orca_available: false,
            orca_error: None,
            agents,
            logged_in_agents: jeo_bot_types::CliAgentKind::ALL.to_vec(),
            total_available_models: 7,
        };
        let api_providers: Vec<jeo_bot_types::ApiProviderStatus> =
            jeo_bot_types::API_PROVIDER_NAMES
                .iter()
                .map(|&name| {
                    let is_local = matches!(name, "ollama" | "lmstudio");
                    jeo_bot_types::ApiProviderStatus {
                        provider: name.into(),
                        display_name: jeo_bot_types::api_provider_display_name(name).into(),
                        kind: if is_local { "local" } else { "api" }.into(),
                        configured: name == "openai" || name == "ollama",
                        auth_source: if is_local { "local" } else { "stored_key" }.into(),
                        has_stored_key: name == "openai",
                        api_key_env: None,
                        env_key_present: false,
                        base_url: None,
                        default_base_url: jeo_bot_types::api_provider_default_base_url(name).into(),
                        default_model: jeo_bot_types::api_provider_default_model(name).into(),
                        enabled: true,
                        available: name == "openai",
                        availability_reason: None,
                        models: vec![jeo_bot_types::api_provider_default_model(name).into()],
                        updated_at: None,
                        allow_local: is_local,
                        key_origin_bound: name == "openai",
                    }
                })
                .collect();

        app.apply_providers_snapshot(snap, api_providers, None);
        app.switch_view(state::TuiView::AgentsJev);

        let total_rows =
            jeo_bot_types::CliAgentKind::ALL.len() + jeo_bot_types::API_PROVIDER_NAMES.len();
        for (w, h) in [(80u16, 24u16), (110u16, 30u16)] {
            app.agent_cursor = 0;
            let mut seen_providers = std::collections::BTreeSet::new();
            let mut saw_cli_hint = false;
            for step in 0..total_rows {
                let screen = render_to_string(&app, w, h);
                assert!(
                    !screen.contains("/provider set"),
                    "L3 regression at {w}x{h}:\n{screen}"
                );
                if screen.contains("jeo-bot provider set") {
                    saw_cli_hint = true;
                }
                for name in jeo_bot_types::API_PROVIDER_NAMES {
                    if screen.contains(name) {
                        seen_providers.insert(name);
                    }
                }
                if step + 1 < total_rows {
                    let actions = app.handle_key(key(KeyCode::Down));
                    assert!(actions.is_empty());
                }
            }
            assert!(saw_cli_hint, "missing CLI hint at {w}x{h}");
            for name in jeo_bot_types::API_PROVIDER_NAMES {
                assert!(
                    seen_providers.contains(name),
                    "provider '{name}' was never visible when scrolling at {w}x{h}; seen={seen_providers:?}"
                );
            }
        }

        // Pressing Enter on available API row (openai, immediately after all OAuth/ACP rows) emits SelectProvider without panicking.
        app.agent_cursor = jeo_bot_types::CliAgentKind::ALL.len();
        let acts = app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            acts,
            vec![TuiAction::SelectProvider {
                provider: "openai".into(),
                model: Some("gpt-4o-mini".into()),
            }]
        );
        // Pressing Enter on unavailable API row (anthropic, 2nd API row) sets safe CLI hint notice.
        app.agent_cursor = jeo_bot_types::CliAgentKind::ALL.len() + 1;
        let acts2 = app.handle_key(key(KeyCode::Enter));
        assert!(acts2.is_empty());
        assert!(app
            .notice
            .as_deref()
            .is_some_and(|n| n.contains("jeo-bot provider set anthropic --api-key-stdin")));
    }

    #[test]
    fn wave1_tui_views_slash_commands_and_needs_you_selection() {
        let mut app = TuiApp::new(
            "alpha",
            true,
            ExecutionMode::Auto,
            ThinkingLevel::Auto,
            "default",
        );
        app.items.push(jeo_bot_types::ItemRecord {
            id: 7,
            bot_slug: "alpha".into(),
            title: "Choose rollout".into(),
            description: String::new(),
            done_means: String::new(),
            status: jeo_bot_types::ItemState::NeedsYou,
            assignee: "owner".into(),
            version: 2,
            waiting_note: None,
            waiting_since: None,
            waiting_checkback_sent_at: None,
            closed_reason: None,
            created_at: "2026-12-28T00:00:00Z".into(),
            updated_at: "2026-12-28T00:00:00Z".into(),
            closed_at: None,
        });
        app.selected_item_detail = Some(jeo_bot_types::ItemDetail {
            item: app.items[0].clone(),
            events: Vec::new(),
            links: Vec::new(),
            questions: vec![jeo_bot_types::ItemQuestion {
                id: 11,
                item_id: 7,
                batch_id: 1,
                question_index: 0,
                prompt: "Deploy strategy?".into(),
                options: vec!["Canary".into(), "BlueGreen".into()],
                recommended: Some(1),
                multi: false,
                status: "open".into(),
                created_at: "2026-12-28T00:00:00Z".into(),
            }],
            answers: Vec::new(),
        });

        // Switch via slash commands and render both EN & KO
        for cmd in ["/items", "/worktree", "/auto"] {
            app.focus = state::FocusPane::Input;
            for ch in cmd.chars() {
                app.handle_key(key(KeyCode::Char(ch)));
            }
            let acts = app.handle_key(key(KeyCode::Enter));
            assert!(acts.contains(&TuiAction::RefreshWave1), "{cmd} -> {acts:?}");
            let en_screen = render_to_string(&app, 120, 32);
            assert!(!en_screen.trim().is_empty());
            app.lang = state::TuiLang::Ko;
            let ko_screen = render_to_string(&app, 120, 32);
            assert!(!ko_screen.trim().is_empty());
            app.lang = state::TuiLang::En;
        }

        // Wave 3 views: populate real data and chain /session -> /plugin -> /tools WITHOUT Esc/focus reset (L9)
        app.sessions.push(jeo_bot_types::ProviderSessionRecord {
            id: "sess_demo42".into(),
            bot_slug: "alpha".into(),
            parent_bot_slug: Some("alpha".into()),
            provider: "codex".into(),
            model: Some("gpt-5".into()),
            account_id: None,
            worktree_path: "/tmp/wt".into(),
            native_session_id: Some("thread-99".into()),
            state: jeo_bot_types::ProviderSessionState::Active,
            turn_count: 3,
            live_preamble_delivered: false,
            parent_session_id: None,
            compacted_summary: None,
            capabilities_json: "{}".into(),
            created_at: "2026-12-28T00:00:00Z".into(),
            updated_at: "2026-12-28T00:00:00Z".into(),
            stopped_at: None,
        });
        app.plugins.push(jeo_bot_types::PluginRegistryRecord {
            plugin_key: "acme.guard".into(),
            publisher: "acme".into(),
            plugin_id: "guard".into(),
            version: "1.2.3".into(),
            manifest_version: 2,
            plugin_api: "1.0".into(),
            execution_tier: jeo_bot_types::PluginExecutionTier::Declarative,
            content_sha256: "abc123def456".into(),
            state: jeo_bot_types::PluginLifecycleState::Enabled,
            capabilities: Vec::new(),
            hooks_json: "[]".into(),
            extensions_json: "{}".into(),
            install_path: "/tmp/acme.guard".into(),
            quarantine_reason: None,
            revoked_reason: None,
            installed_at: "2026-12-28T00:00:00Z".into(),
            updated_at: "2026-12-28T00:00:00Z".into(),
        });
        app.bot_tools.push(jeo_bot_types::BotMcpToolRecord {
            bot_slug: "alpha".into(),
            server_name: "docs-srv".into(),
            transport: "http".into(),
            target: "https://example.invalid/mcp".into(),
            enabled: true,
            pinned_origin: Some("https://example.invalid".into()),
            tool_digests_json: "{}".into(),
            revocation_generation: 1,
            updated_at: "2026-12-28T00:00:00Z".into(),
        });
        app.standalone_skills
            .push(jeo_bot_kg::StandaloneSkillSummary {
                name: "git-worktree".into(),
                description: "Worktree workflow".into(),
                source: "bundled".into(),
                has_toon: true,
                has_skill_md: true,
                toon_bytes: 120,
                lifecycle_state: None,
                references: vec!["references/cli.md".into()],
            });

        app.focus = state::FocusPane::Input;
        for (cmd, en_needle, ko_needle, data_needle) in [
            (
                "/session",
                "Persistent Multi-Turn Provider Sessions",
                "지속형 멀티턴 프로바이더 세션",
                "sess_demo42",
            ),
            (
                "/plugin",
                "Plugins v2 Registry & Integrity",
                "플러그인 v2 레지스트리",
                "acme.guard",
            ),
            (
                "/tools",
                "Bot MCP Tools & Standalone Skills",
                "봇 MCP 도구",
                "docs-srv",
            ),
        ] {
            for ch in cmd.chars() {
                app.handle_key(key(KeyCode::Char(ch)));
            }
            let acts = app.handle_key(key(KeyCode::Enter));
            assert!(acts.contains(&TuiAction::RefreshWave3), "{cmd} -> {acts:?}");
            for (w, h) in [(120, 32), (80, 24)] {
                let en_screen = render_to_string(&app, w, h);
                assert!(
                    en_screen.contains(en_needle),
                    "{cmd} {w}x{h} missing EN header '{en_needle}':\n{en_screen}"
                );
                assert!(
                    en_screen.contains(data_needle),
                    "{cmd} {w}x{h} missing data '{data_needle}':\n{en_screen}"
                );
                assert!(
                    en_screen.contains(&format!("[{}]", app.active_view.index())),
                    "{cmd} {w}x{h} active tab index hidden:\n{en_screen}"
                );
                app.lang = state::TuiLang::Ko;
                let ko_screen = render_to_string(&app, w, h);
                assert!(
                    ko_screen.contains(ko_needle),
                    "{cmd} {w}x{h} missing KO header '{ko_needle}':\n{ko_screen}"
                );
                assert!(
                    ko_screen.contains(data_needle),
                    "{cmd} {w}x{h} missing KO data '{data_needle}':\n{ko_screen}"
                );
                app.lang = state::TuiLang::En;
            }
        }

        // /watch-pr emits WatchPrQuick
        app.focus = state::FocusPane::Input;
        for ch in "/watch-pr org/repo#42".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![TuiAction::WatchPrQuick {
                pr_ref: "org/repo#42".into()
            }]
        );

        // Needs you single-select option 2 inside Items view
        app.switch_view(state::TuiView::Items);
        let ans_acts = app.handle_key(key(KeyCode::Char('2')));
        assert_eq!(
            ans_acts,
            vec![TuiAction::AnswerItemQuestion {
                item_id: 7,
                question_id: 11,
                selected_options: vec![2],
                custom_text: None,
            }]
        );

        // L4: KO headings localized on Orch view & multi-NeedsYou cycling works
        app.lang = state::TuiLang::Ko;
        app.switch_view(state::TuiView::Orch);
        let ko_orch = render_to_string(&app, 120, 32);
        assert!(ko_orch.contains("워크트리:"), "{ko_orch}");
        assert!(ko_orch.contains("워커:"), "{ko_orch}");
        assert!(ko_orch.contains("메일:"), "{ko_orch}");

        let item2 = jeo_bot_types::ItemRecord {
            id: 8,
            bot_slug: "alpha".into(),
            title: "Second decision".into(),
            description: "".into(),
            done_means: "".into(),
            status: jeo_bot_types::ItemState::NeedsYou,
            assignee: "owner".into(),
            version: 1,
            waiting_note: None,
            waiting_since: None,
            waiting_checkback_sent_at: None,
            closed_reason: None,
            created_at: "2026-12-28T00:00:00Z".into(),
            updated_at: "2026-12-28T00:00:00Z".into(),
            closed_at: None,
        };
        app.item_details_by_id
            .insert(7, app.selected_item_detail.clone().unwrap());
        app.item_details_by_id.insert(
            8,
            jeo_bot_types::ItemDetail {
                item: item2.clone(),
                events: Vec::new(),
                links: Vec::new(),
                questions: vec![jeo_bot_types::ItemQuestion {
                    id: 22,
                    item_id: 8,
                    batch_id: 1,
                    question_index: 0,
                    prompt: "Proceed with #8?".into(),
                    options: vec!["Yes".into(), "No".into()],
                    recommended: Some(1),
                    multi: false,
                    status: "open".into(),
                    created_at: "2026-12-28T00:00:00Z".into(),
                }],
                answers: Vec::new(),
            },
        );
        app.items.push(item2);
        app.switch_view(state::TuiView::Items);
        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.active_item_detail().map(|d| d.item.id), Some(8));
        let ans2 = app.handle_key(key(KeyCode::Char('1')));
        assert_eq!(
            ans2,
            vec![TuiAction::AnswerItemQuestion {
                item_id: 8,
                question_id: 22,
                selected_options: vec![1],
                custom_text: None,
            }]
        );
    }

    #[test]
    fn wave2_agents_capabilities_jev_slash_and_80x24_en_ko_render() {
        let mut app = TuiApp::new(
            "sec",
            true,
            ExecutionMode::Auto,
            ThinkingLevel::Auto,
            "global",
        );

        for (cmd, expected) in [
            (
                "/agents capabilities grok",
                TuiAction::ShowAgentCapabilities {
                    agent: jeo_bot_types::CliAgentKind::Grok,
                },
            ),
            ("/jev status", TuiAction::RefreshEvolve),
            (
                "/jev backend ollama",
                TuiAction::SetJevBackend {
                    backend: jeo_bot_types::JevBackendKind::Ollama,
                },
            ),
            ("/jev trace", TuiAction::ShowJevTrace),
        ] {
            app.focus = state::FocusPane::Input;
            app.input = cmd.to_string();
            app.cursor_chars = cmd.chars().count();
            assert_eq!(app.handle_key(key(KeyCode::Enter)), vec![expected], "{cmd}");
        }

        let snap = jeo_bot_types::LoginRouterSnapshot {
            checked_at: "2026-12-29T00:00:00Z".into(),
            orca_available: false,
            orca_error: None,
            agents: vec![jeo_bot_types::AgentAuthStatus {
                agent: jeo_bot_types::CliAgentKind::Grok,
                display_name: "Grok ACP".into(),
                installed: true,
                version: Some("1.0.0".into()),
                logged_in: true,
                cli_session_logged_in: true,
                auth_source: jeo_bot_types::AuthSource::CliSession,
                auth_method: Some("acp".into()),
                account_label: None,
                default_model: Some("grok-4".into()),
                models: vec![jeo_bot_types::AgentModelInfo {
                    agent: jeo_bot_types::CliAgentKind::Grok,
                    id: "grok-4".into(),
                    display_name: "Grok 4".into(),
                    source: jeo_bot_types::ModelSource::Discovered,
                    available: true,
                    is_default: true,
                    roles: vec![jeo_bot_types::AgentRole::Chat],
                    supports_thinking: true,
                    locked_reason: None,
                }],
                orca_accounts: Vec::new(),
                orca_active_account: None,
                orca_selection_applies_to_direct_cli: false,
                managed_accounts: vec![jeo_bot_types::ManagedAccountSummary {
                    id: "acct-1".into(),
                    agent: jeo_bot_types::CliAgentKind::Grok,
                    label: "work".into(),
                    jeo_provider: None,
                    active: true,
                    logged_in: true,
                    model_count: 1,
                    applies_to_direct_cli: true,
                    is_system: false,
                    cooldown_until: Some("2026-12-29T01:00:00Z".into()),
                    last_error_kind: Some("rate_limit".into()),
                    consecutive_failures: 1,
                    auto_switch_eligible: false,
                    in_cooldown: true,
                }],
                active_managed_account: Some("acct-1".into()),
                auth_note: None,
                remediation: None,
                supports_chat: true,
                supports_coding: true,
                supports_model_discovery: true,
                is_acp: true,
                auto_switch_eligible: false,
                capabilities: jeo_bot_types::CliAgentKind::Grok.session_capabilities(),
            }],
            logged_in_agents: vec![jeo_bot_types::CliAgentKind::Grok],
            total_available_models: 1,
        };
        app.apply_providers_snapshot(snap, Vec::new(), None);
        app.evolve_overview = Some(jeo_bot_bots::EvolveOverview {
            bot: Some("sec".into()),
            jev: jeo_bot_bots::JevOverviewView {
                mode: "advisory".into(),
                op_modes: std::collections::BTreeMap::new(),
                backend: "lm_studio".into(),
                backend_url: Some("http://127.0.0.1:1234".into()),
                backend_model: Some("qev-0.8b".into()),
                api_key_env: None,
                backend_configs: std::collections::BTreeMap::new(),
                review_on_error: "deny".into(),
                fallback_backends: vec!["offline_fallback".into()],
                qev_gateway_url: "http://127.0.0.1:8017".into(),
                bge_embed_url: "http://127.0.0.1:18018".into(),
                bge_reranker_url: "http://127.0.0.1:18019".into(),
                config_error: None,
                bulkhead_in_flight: false,
                bulkhead_high_waiters: 0,
                bulkhead_wait_cap_ms: 500,
                cache_entries: 0,
                breakers: Vec::new(),
                recent_decisions: Vec::new(),
                receipt_entries: Vec::new(),
                shadow_report: jeo_bot_kg::JevShadowReport {
                    total_rows: 0,
                    agreements: 0,
                    agreement_rate: 0.0,
                    avg_baseline_latency_ms: 0.0,
                    avg_jev_latency_ms: 0.0,
                    avg_confidence: 0.0,
                    by_op: std::collections::BTreeMap::new(),
                },
                recent_shadow: Vec::new(),
                rtk: jeo_bot_bots::RtkCompressionSummary {
                    total_runs: 0,
                    total_original_bytes: 0,
                    total_compressed_bytes: 0,
                    total_omitted_bytes: 0,
                    estimated_tokens_saved: 0,
                    savings_percent: 0,
                    recent_recalls: Vec::new(),
                },
                p2_eval: jeo_bot_jev::IdleP2EvalSnapshot {
                    active_interactive_turns: 0,
                    bulkhead_in_flight: false,
                    bulkhead_high_waiters: 0,
                    completed: 0,
                    yielded_busy: 0,
                    deferred: 0,
                },
            },
            ontology: jeo_bot_bots::OntologyOverviewView {
                kg_storage: jeo_bot_bots::KgStorageSummary {
                    exists: true,
                    schema_version: 1,
                    db_bytes: 4096,
                    wal_bytes: 0,
                    total_bytes: 4096,
                    max_bytes: 1024 * 1024,
                    page_size: 4096,
                    page_count: 1,
                    max_page_count: 256,
                    usage_percent: 0.4,
                    pending_wal_scrub: false,
                },
                bot_slug: Some("sec".into()),
                drift: jeo_bot_kg::OntologyDriftOverview {
                    bot_slug: "sec".into(),
                    active_types: 0,
                    candidate_types: 0,
                    active_predicates: 0,
                    entities: 0,
                    relations: 0,
                    latest_version: None,
                    latest_schema_hash: None,
                    drift_score: 0.0,
                    reclassified_ratio: 0.0,
                    drift_threshold: 0.35,
                    drift_halted: false,
                    violations: Vec::new(),
                    snapshots: Vec::new(),
                },
            },
            skills: jeo_bot_bots::SkillsOverviewView {
                pending_confirm: Vec::new(),
                quarantined: Vec::new(),
                all_skills: Vec::new(),
            },
            cua: jeo_bot_bots::CuaStatusView {
                enabled: false,
                allowed_actions: Vec::new(),
                max_actions_per_min: 10,
                max_steps: 20,
                max_repeats: 3,
                require_jev_p0_enforce: true,
                require_hitl_for_sensitive: true,
                config_error: None,
                evaluated_count: 0,
                receipt_count: 0,
                receipt_coverage_pct: None,
                allowed_count: 0,
                denied_count: 0,
                needs_confirm_count: 0,
                recent_receipts: Vec::new(),
                recent_denials: Vec::new(),
            },
            rattle_compiler_executed: false,
        });
        app.switch_view(state::TuiView::AgentsJev);
        for lang in [state::TuiLang::En, state::TuiLang::Ko] {
            app.lang = lang;
            let screen = render_to_string(&app, 80, 24);
            assert!(screen.contains("[ACP]"), "{lang:?}:\n{screen}");
            assert!(screen.contains("CD"), "{lang:?}:\n{screen}");
            assert!(screen.contains("lm_studio"), "{lang:?}:\n{screen}");
            assert!(screen.contains("deny"), "{lang:?}:\n{screen}");
            for line in screen.lines() {
                assert!(
                    Span::raw(line).width() <= 80,
                    "{lang:?} 80-col overflow: {line:?}"
                );
            }
        }
    }

    #[test]
    fn s_l6_all_18_agents_80x24_caps_receipts_and_c_key() {
        let mut app = TuiApp::new(
            "sec",
            true,
            ExecutionMode::Auto,
            ThinkingLevel::Auto,
            "global",
        );

        let agents: Vec<jeo_bot_types::AgentAuthStatus> = jeo_bot_types::CliAgentKind::ALL
            .iter()
            .copied()
            .map(|kind| {
                let is_claude = kind == jeo_bot_types::CliAgentKind::Claude;
                let managed_accounts = if is_claude {
                    vec![
                        jeo_bot_types::ManagedAccountSummary {
                            id: "system".into(),
                            agent: kind,
                            label: "System default".into(),
                            jeo_provider: None,
                            active: false,
                            logged_in: true,
                            model_count: 1,
                            applies_to_direct_cli: true,
                            is_system: true,
                            cooldown_until: None,
                            last_error_kind: None,
                            consecutive_failures: 0,
                            auto_switch_eligible: true,
                            in_cooldown: false,
                        },
                        jeo_bot_types::ManagedAccountSummary {
                            id: "acct-cool".into(),
                            agent: kind,
                            label: "work-cool".into(),
                            jeo_provider: None,
                            active: true,
                            logged_in: true,
                            model_count: 1,
                            applies_to_direct_cli: true,
                            is_system: false,
                            cooldown_until: Some("2026-12-29T02:00:00Z".into()),
                            last_error_kind: Some("rate_limit".into()),
                            consecutive_failures: 1,
                            auto_switch_eligible: true,
                            in_cooldown: true,
                        },
                    ]
                } else {
                    Vec::new()
                };
                jeo_bot_types::AgentAuthStatus {
                    agent: kind,
                    display_name: kind.as_str().to_string(),
                    installed: true,
                    version: Some("1.0.0".into()),
                    logged_in: true,
                    cli_session_logged_in: true,
                    auth_source: jeo_bot_types::AuthSource::CliSession,
                    auth_method: Some("cli".into()),
                    account_label: None,
                    default_model: Some("m".into()),
                    models: Vec::new(),
                    orca_accounts: Vec::new(),
                    orca_active_account: None,
                    orca_selection_applies_to_direct_cli: false,
                    managed_accounts,
                    active_managed_account: is_claude.then(|| "acct-cool".into()),
                    auth_note: None,
                    remediation: None,
                    supports_chat: true,
                    supports_coding: true,
                    supports_model_discovery: true,
                    is_acp: kind.is_acp(),
                    auto_switch_eligible: is_claude,
                    capabilities: kind.session_capabilities(),
                }
            })
            .collect();
        assert_eq!(agents.len(), 18);

        let snap = jeo_bot_types::LoginRouterSnapshot {
            checked_at: "2026-12-29T00:00:00Z".into(),
            orca_available: false,
            orca_error: None,
            agents,
            logged_in_agents: jeo_bot_types::CliAgentKind::ALL.to_vec(),
            total_available_models: 18,
        };
        app.apply_providers_snapshot(snap, Vec::new(), None);
        app.evolve_overview = Some(jeo_bot_bots::EvolveOverview {
            bot: Some("sec".into()),
            jev: jeo_bot_bots::JevOverviewView {
                mode: "advisory".into(),
                op_modes: std::collections::BTreeMap::new(),
                backend: "ollama".into(),
                backend_url: Some("http://127.0.0.1:11434".into()),
                backend_model: Some("qwen3:0.6b".into()),
                api_key_env: None,
                backend_configs: std::collections::BTreeMap::new(),
                review_on_error: "deny".into(),
                fallback_backends: vec!["offline_fallback".into()],
                qev_gateway_url: "http://127.0.0.1:8017".into(),
                bge_embed_url: "http://127.0.0.1:18018".into(),
                bge_reranker_url: "http://127.0.0.1:18019".into(),
                config_error: None,
                bulkhead_in_flight: false,
                bulkhead_high_waiters: 0,
                bulkhead_wait_cap_ms: 500,
                cache_entries: 0,
                breakers: Vec::new(),
                recent_decisions: Vec::new(),
                receipt_entries: Vec::new(),
                shadow_report: jeo_bot_kg::JevShadowReport {
                    total_rows: 0,
                    agreements: 0,
                    agreement_rate: 0.0,
                    avg_baseline_latency_ms: 0.0,
                    avg_jev_latency_ms: 0.0,
                    avg_confidence: 0.0,
                    by_op: std::collections::BTreeMap::new(),
                },
                recent_shadow: Vec::new(),
                rtk: jeo_bot_bots::RtkCompressionSummary {
                    total_runs: 0,
                    total_original_bytes: 0,
                    total_compressed_bytes: 0,
                    total_omitted_bytes: 0,
                    estimated_tokens_saved: 0,
                    savings_percent: 0,
                    recent_recalls: Vec::new(),
                },
                p2_eval: jeo_bot_jev::IdleP2EvalSnapshot {
                    active_interactive_turns: 0,
                    bulkhead_in_flight: false,
                    bulkhead_high_waiters: 0,
                    completed: 0,
                    yielded_busy: 0,
                    deferred: 0,
                },
            },
            ontology: jeo_bot_bots::OntologyOverviewView {
                kg_storage: jeo_bot_bots::KgStorageSummary {
                    exists: true,
                    schema_version: 1,
                    db_bytes: 4096,
                    wal_bytes: 0,
                    total_bytes: 4096,
                    max_bytes: 1024 * 1024,
                    page_size: 4096,
                    page_count: 1,
                    max_page_count: 256,
                    usage_percent: 0.4,
                    pending_wal_scrub: false,
                },
                bot_slug: Some("sec".into()),
                drift: jeo_bot_kg::OntologyDriftOverview {
                    bot_slug: "sec".into(),
                    active_types: 0,
                    candidate_types: 0,
                    active_predicates: 0,
                    entities: 0,
                    relations: 0,
                    latest_version: None,
                    latest_schema_hash: None,
                    drift_score: 0.0,
                    reclassified_ratio: 0.0,
                    drift_threshold: 0.35,
                    drift_halted: false,
                    violations: Vec::new(),
                    snapshots: Vec::new(),
                },
            },
            skills: jeo_bot_bots::SkillsOverviewView {
                pending_confirm: Vec::new(),
                quarantined: Vec::new(),
                all_skills: Vec::new(),
            },
            cua: jeo_bot_bots::CuaStatusView {
                enabled: false,
                allowed_actions: Vec::new(),
                max_actions_per_min: 10,
                max_steps: 20,
                max_repeats: 3,
                require_jev_p0_enforce: true,
                require_hitl_for_sensitive: true,
                config_error: None,
                evaluated_count: 0,
                receipt_count: 0,
                receipt_coverage_pct: None,
                allowed_count: 0,
                denied_count: 0,
                needs_confirm_count: 0,
                recent_receipts: Vec::new(),
                recent_denials: Vec::new(),
            },
            rattle_compiler_executed: false,
        });

        app.switch_view(state::TuiView::AgentsJev);
        app.agent_cursor = 1; // Claude (index 1 after Agy)
        if let Some(idx) = app.agents_snapshot.as_ref().and_then(|s| {
            s.agents
                .iter()
                .position(|a| a.agent == jeo_bot_types::CliAgentKind::Claude)
        }) {
            app.agent_cursor = idx;
        }
        app.account_cursor = 0; // "System default"

        for (lang, cap_needle) in [(state::TuiLang::En, "Caps:"), (state::TuiLang::Ko, "기능:")] {
            app.lang = lang;
            let screen = render_to_string(&app, 80, 24);
            assert!(
                screen.contains(cap_needle),
                "{lang:?} missing {cap_needle}:\n{screen}"
            );
            assert!(
                screen.contains("receipts:0"),
                "{lang:?} clipped receipts count:\n{screen}"
            );
            for line in screen.lines() {
                assert!(
                    Span::raw(line).width() <= 80,
                    "{lang:?} 80-col overflow: {line:?}"
                );
            }
        }

        let actions = app.handle_key(key(KeyCode::Char('c')));
        assert_eq!(
            actions,
            vec![TuiAction::ClearAccountCooldown {
                agent: jeo_bot_types::CliAgentKind::Claude,
                account: Some("acct-cool".into()),
            }],
            "c key must skip System default and target cooling managed account"
        );
    }

    #[test]
    fn wave4_views_render_en_ko_and_fit_80x24() {
        let mut app = state::TuiApp::new(
            "alpha",
            true,
            jeo_bot_types::ExecutionMode::Auto,
            jeo_bot_types::ThinkingLevel::Auto,
            "default",
        );
        app.connectors.push(jeo_bot_types::ConnectorBinding {
            id: "cb_1".into(),
            bot_slug: "alpha".into(),
            kind: jeo_bot_types::ConnectorKind::Github,
            workspace_id: "org/repo".into(),
            display_name: "org/repo".into(),
            enabled: true,
            token_env: None,
            auth_mode: "pat".into(),
            members: vec!["alice".into()],
            allowed_role_ids: Vec::new(),
            google_enabled: false,
            mentions_known: true,
            skill_bound: true,
            config_json: "{}".into(),
            created_at: "2026-12-30T00:00:00Z".into(),
            updated_at: "2026-12-30T00:00:00Z".into(),
        });
        app.webhooks.push(jeo_bot_types::WebhookHookRecord {
            hook_id: "wh_demo1".into(),
            bot_slug: "alpha".into(),
            name: "ci-hook".into(),
            adapter: jeo_bot_types::WebhookAdapter::Github,
            state: jeo_bot_types::WebhookHookState::Live,
            rev: 1,
            epoch: 0,
            key_generation: 1,
            previous_key_expires_at: None,
            rule_json: "{}".into(),
            hourly_cap: 200,
            refusal_burst_count: 0,
            last_notice: None,
            created_at: "2026-12-30T00:00:00Z".into(),
            updated_at: "2026-12-30T00:00:00Z".into(),
        });
        app.suggestions.push(jeo_bot_types::BotSuggestion {
            id: "sug_1".into(),
            bot_slug: "alpha".into(),
            source: "git".into(),
            title: "Check stale branch".into(),
            why: "clean read-only scan".into(),
            ask: "Review branch".into(),
            status: jeo_bot_types::BotSuggestionStatus::Pending,
            created_at: "2026-12-30T00:00:00Z".into(),
            updated_at: "2026-12-30T00:00:00Z".into(),
        });
        app.home_chats.push(jeo_bot_types::BotHomeChat {
            id: "chat_1".into(),
            bot_slug: "alpha".into(),
            person_id: "owner".into(),
            title: "Main".into(),
            is_active: true,
            created_by: "owner".into(),
            created_at: "2026-12-30T00:00:00Z".into(),
            updated_at: "2026-12-30T00:00:00Z".into(),
        });
        app.inline_visuals.push("chart.html".into());

        app.focus = state::FocusPane::Input;
        for (cmd, en_needle, ko_needle, data_needle) in [
            (
                "/connectors",
                "Standalone Multi-Plane Connectors",
                "독립형 멀티플레인 커넥터",
                "org/repo",
            ),
            (
                "/webhooks",
                "Signed Webhooks & Ledger FSM",
                "서명 웹훅",
                "wh_demo1",
            ),
            (
                "/suggestions",
                "Look-Around & Suggestions",
                "둘러보기",
                "sug_1",
            ),
            (
                "/tidy-up",
                "Memory Tidy-Up, Home Chats & Visuals",
                "기억 정리",
                "chat_1",
            ),
        ] {
            for ch in cmd.chars() {
                app.handle_key(key(KeyCode::Char(ch)));
            }
            let acts = app.handle_key(key(KeyCode::Enter));
            assert!(acts.contains(&TuiAction::RefreshWave4), "{cmd} -> {acts:?}");
            for (w, h) in [(120, 32), (80, 24)] {
                app.lang = state::TuiLang::En;
                let en_screen = render_to_string(&app, w, h);
                assert!(
                    en_screen.contains(en_needle),
                    "{cmd} {w}x{h} missing EN:\n{en_screen}"
                );
                assert!(
                    en_screen.contains(data_needle),
                    "{cmd} {w}x{h} missing data:\n{en_screen}"
                );
                app.lang = state::TuiLang::Ko;
                let ko_screen = render_to_string(&app, w, h);
                assert!(
                    ko_screen.contains(ko_needle),
                    "{cmd} {w}x{h} missing KO:\n{ko_screen}"
                );
                for line in ko_screen.lines() {
                    assert!(
                        Span::raw(line).width() <= w as usize,
                        "{cmd} {w}x{h} overflow: {line:?}"
                    );
                }
            }
        }
    }
}
