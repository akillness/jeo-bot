mod confirm_card;
pub mod render;
pub mod state;
mod words;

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

    /// Temporarily exit raw mode and alternate screen so interactive subprocesses
    /// (e.g. `claude auth login`) can own the terminal, then cleanly restore TUI state.
    pub fn suspend_and_run<T, F: FnOnce() -> T>(&mut self, f: F) -> Result<T, String> {
        restore_terminal_if_active();
        let output = f();
        if let Err(err) = enable_raw_mode() {
            restore_terminal_if_active();
            return Err(format!("failed to re-enable raw mode after login: {err}"));
        }
        RAW_MODE_ACTIVE.store(true, Ordering::SeqCst);
        let mut stdout = io::stdout();
        if let Err(err) = execute!(stdout, EnterAlternateScreen, Hide) {
            restore_terminal_if_active();
            return Err(format!(
                "failed to re-enter alternate screen after login: {err}"
            ));
        }
        if let Err(err) = self.terminal.clear() {
            restore_terminal_if_active();
            return Err(format!("failed to redraw terminal after login: {err}"));
        }
        Ok(output)
    }
}

pub struct TuiTermHandle<'a>(&'a mut TerminalGuard);

impl TuiTermHandle<'_> {
    pub fn suspend<T>(&mut self, f: impl FnOnce() -> T) -> Result<T, String> {
        self.0.suspend_and_run(f)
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
        app.show_unless_busy(id);
        app.notice = Some(app.confirm_notice(id));
    }
    *last_seen_event_id = if event_count < MAX_BATCH {
        latest.max(max_ev_id)
    } else {
        max_ev_id
    };
    Ok(true)
}

pub fn run_tui_loop_with_term<F>(
    app: &mut TuiApp,
    event_rx: Receiver<TaskActivityEvent>,
    mut on_action: F,
) -> Result<(), String>
where
    F: FnMut(TuiAction, &mut TuiApp, &mut TuiTermHandle<'_>) -> Result<(), String>,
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
            let mut handle = TuiTermHandle(&mut guard);
            let _ = on_action(TuiAction::SyncExternal, app, &mut handle);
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
                    let mut handle = TuiTermHandle(&mut guard);
                    if let Err(err) = on_action(action, app, &mut handle) {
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
        DelegationProvenance, DelegationTaskKind, ExecutionMode, RouterProfile, TaskEventRecord,
        TaskExecutionOptions, TaskRecord, TaskState, ThinkingLevel,
    };
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::text::Span;

    pub(super) fn sample_task(id: u64, title: &str, state: TaskState) -> TaskRecord {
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
            error_code: None,
            confirm_question: None,
            confirm_options: Vec::new(),
            confirm_choice_index: None,
            confirm_choice_label: None,
            parent_task_id: None,
            session_id: None,
            created_at: "2026-12-26T00:00:00Z".to_string(),
            started_at: Some("2026-12-26T00:00:01Z".to_string()),
            updated_at: "2026-12-26T00:00:02Z".to_string(),
            finished_at: None,
        }
    }

    pub(super) fn render_to_string(app: &TuiApp, width: u16, height: u16) -> String {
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

    pub(super) fn key(code: KeyCode) -> KeyEvent {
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
        assert!(router_screen.contains("Working 1 · Waits for you 0 · Done 1"));
        assert!(router_screen.contains("Memory: 42 lines, 7 notes"));

        app.mode = ExecutionMode::Pinned {
            provider: "openai".to_string(),
            model: Some("gpt-4o".to_string()),
        };
        let pinned_screen = render_to_string(&app, 120, 30);
        assert!(pinned_screen.contains("pinned:openai/gpt-4o"));

        // Without room the memory goes first, then the counts are letters. Nothing in the memory
        // has nothing to say.
        let narrow = render_to_string(&app, 80, 24);
        assert!(narrow.contains("R:1 C:0 D:1"), "{narrow}");
        app.lang = state::TuiLang::Ko;
        let korean = render_to_string(&app, 120, 30);
        assert!(
            korean.contains("작업 중 1 · 확인할 일 0 · 완료 1"),
            "{korean}"
        );
        assert!(korean.contains("기억: 42줄, 메모 7개"), "{korean}");
        (app.memory_core_lines, app.memory_recall_count) = (0, 0);
        assert!(!render_to_string(&app, 120, 30).contains("기억:"));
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
        app.card_came_at = None;

        // Parallel task submitted afterwards must not steal selection from #1.
        app.apply_event(TaskActivityEvent::Submitted(sample_task(
            2,
            "Run audit",
            TaskState::Running,
        )));
        assert_eq!(app.selected_task().map(|t| t.id), Some(1));

        let screen = render_to_string(&app, 120, 30);
        assert!(screen.contains("Waits for you — Task #1"));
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

    fn chat_app(tasks: Vec<TaskRecord>) -> TuiApp {
        let level = ThinkingLevel::Auto;
        let mut app = TuiApp::new("secretary", false, ExecutionMode::Auto, level, "global");
        app.replace_tasks(tasks);
        app
    }

    fn selected(app: &TuiApp) -> Option<u64> {
        app.selected_task().map(|t| t.id)
    }

    fn card(id: u64) -> TaskRecord {
        let mut task = sample_task(id, "Fix the parser", TaskState::NeedsConfirm);
        task.confirm_question = Some("May I?".into());
        task.confirm_options = vec!["Proceed".into(), "Cancel".into()];
        task
    }

    #[test]
    fn the_task_that_was_just_sent_is_on_the_screen_with_its_answer() {
        let mut app = chat_app(vec![sample_task(1, "Old one", TaskState::Done)]);
        app.body_scroll = 3;
        app.show_sent(&sample_task(2, "New one", TaskState::Queued));
        assert_eq!((selected(&app), app.body_scroll), (Some(2), 0));
        // The executor tells the same a moment later.
        let sent = sample_task(2, "New one", TaskState::Queued);
        app.apply_event(TaskActivityEvent::Submitted(sent));
        assert_eq!(app.tasks.len(), 2);
        let mut done = sample_task(2, "New one", TaskState::Done);
        done.result_text = Some("Forty-two.".into());
        app.apply_event(TaskActivityEvent::Completed(done));
        let screen = render_to_string(&app, 100, 30);
        assert!(screen.contains("Forty-two."), "{screen}");

        // Work of others stays in the list, and a message counts more than an earlier choice.
        let other = sample_task(3, "From the page", TaskState::Running);
        app.apply_event(TaskActivityEvent::Submitted(other));
        assert_eq!(selected(&app), Some(2));
        app.focus = state::FocusPane::Sidebar;
        app.handle_key(key(KeyCode::Down));
        assert_eq!(selected(&app), Some(1));
        app.focus = state::FocusPane::Input;
        app.show_sent(&sample_task(4, "Again", TaskState::Queued));
        assert_eq!(selected(&app), Some(4));
    }

    #[test]
    fn a_card_that_starts_to_wait_comes_to_the_screen_unless_the_owner_is_busy() {
        let old = || {
            vec![
                sample_task(2, "B", TaskState::Done),
                sample_task(1, "A", TaskState::Done),
            ]
        };
        let come = |app: &mut TuiApp| {
            app.apply_event(TaskActivityEvent::NeedsConfirm(card(3)));
            let notice = app.notice.clone().unwrap();
            assert!(notice.contains("/confirm 3 <n>"), "{notice}");
            assert_eq!(
                notice.contains("Up/Down + Enter"),
                selected(app) == Some(3),
                "{notice}"
            );
            assert_eq!(
                notice.contains("F2, then Up/Down"),
                selected(app) != Some(3),
                "{notice}"
            );
        };
        let mut app = chat_app(old());
        come(&mut app);
        assert_eq!(selected(&app), Some(3));
        let screen = render_to_string(&app, 100, 30);
        assert!(screen.contains("1. Proceed"), "{screen}");
        // A second card does not push the first one away.
        app.apply_event(TaskActivityEvent::NeedsConfirm(card(4)));
        assert_eq!(selected(&app), Some(3));

        let busy: [fn(&mut TuiApp); 5] = [
            |app| {
                app.focus = state::FocusPane::Sidebar;
                app.handle_key(key(KeyCode::Down));
                app.focus = state::FocusPane::Input;
            },
            |app| {
                app.handle_key(key(KeyCode::Char('h')));
            },
            |app| app.open_thinking_picker(),
            |app| app.focus = state::FocusPane::Sidebar,
            |app| app.team_card = Some((2, "Open team runs".into())),
        ];
        for (n, make_busy) in busy.into_iter().enumerate() {
            let mut app = chat_app(old());
            make_busy(&mut app);
            let before = selected(&app);
            come(&mut app);
            assert_eq!(selected(&app), before, "{n}");
        }

        // The keys of the hint lead to the card, also from another view.
        let mut app = chat_app(old());
        app.switch_view(state::TuiView::Tasks);
        come(&mut app);
        app.handle_key(key(KeyCode::F(2)));
        app.handle_key(key(KeyCode::Up));
        assert_eq!(selected(&app), Some(3));
        // The Tasks view has its own selection. A new list, as it loads one, leaves the chat alone.
        let mut app = chat_app(vec![card(9), sample_task(1, "A", TaskState::Done)]);
        app.show_sent(&sample_task(10, "Mine", TaskState::Queued));
        app.switch_view(state::TuiView::Tasks);
        app.handle_key(key(KeyCode::Down));
        let tasks = app.tasks.clone();
        app.replace_tasks(tasks);
        app.switch_view(state::TuiView::Chat);
        assert_eq!(selected(&app), Some(10));
        // Back at the newest task, the next card comes up again.
        let mut app = chat_app(old());
        app.focus = state::FocusPane::Sidebar;
        app.handle_key(key(KeyCode::Down));
        app.handle_key(key(KeyCode::Up));
        app.focus = state::FocusPane::Input;
        come(&mut app);
        assert_eq!(selected(&app), Some(3));
    }

    #[test]
    fn the_page_activity_opens_at_the_newest_task() {
        let mut app = chat_app(vec![sample_task(1, "Old", TaskState::Done)]);
        app.show_sent(&sample_task(2, "New", TaskState::Done));
        let open = |app: &TuiApp| app.selected_task().map(|t| t.id);
        app.handle_key(key(KeyCode::F(2)));
        assert_eq!(open(&app), Some(2));

        // What the owner has chosen there stays, also when another task comes.
        app.handle_key(key(KeyCode::Down));
        assert_eq!(open(&app), Some(1));
        app.apply_event(TaskActivityEvent::Submitted(sample_task(
            3,
            "From the web page",
            TaskState::Running,
        )));
        app.handle_key(key(KeyCode::F(1)));
        app.handle_key(key(KeyCode::F(2)));
        assert_eq!(open(&app), Some(1));

        // With the next message the newest one opens again.
        app.show_sent(&sample_task(4, "Next", TaskState::Running));
        app.handle_key(key(KeyCode::F(1)));
        app.handle_key(key(KeyCode::F(2)));
        assert_eq!(open(&app), Some(4));
    }

    #[test]
    fn the_pages_and_the_steps_have_the_words_of_the_web_page() {
        let mut task = sample_task(1, "Ask", TaskState::Running);
        task.stage = "calling_provider".to_string();
        let mut app = chat_app(vec![task.clone()]);
        app.apply_event(TaskActivityEvent::Updated(task));
        for width in [80, 120] {
            app.lang = state::TuiLang::En;
            let screen = render_to_string(&app, width, 30);
            let names = [
                "Chat",
                "Activity",
                "Skills",
                "Memory",
                "AI accounts",
                "Screen",
            ];
            for (i, name) in names.iter().enumerate() {
                let (wide, narrow) = (format!("[{}] {name}", i + 1), format!("[{}]{name}", i + 1));
                assert!(
                    screen.contains(&wide) || screen.contains(&narrow),
                    "{screen}"
                );
            }
            assert!(screen.contains("Step: asking the AI"), "{screen}");
            assert!(screen.contains("Task #1: asking the AI"), "{screen}");
            assert!(!screen.contains("calling_provider"), "{screen}");
            assert!(!screen.contains("fallbacks"), "{screen}");

            app.lang = state::TuiLang::Ko;
            let screen = render_to_string(&app, width, 30);
            let tabs = "[1] 대화   [2] 활동   [3] 스킬   [4] 기억   [5] AI 계정   [6] 화면 조작";
            assert!(screen.contains(tabs), "{screen}");
            assert!(screen.contains("작업 #1 · 작업 중"), "{screen}");
            assert!(screen.contains("단계: AI 호출"), "{screen}");
        }
        // The host's own two tasks of a team run have an English word in front of the request.
        let mut plan = sample_task(2, "Plan: Plan: 여행", TaskState::Done);
        plan.execution_options.delegation = Some(DelegationProvenance {
            run_id: "run-1".to_string(),
            kind: DelegationTaskKind::Plan,
            item_ordinal: None,
        });
        app.show_sent(&plan);
        let screen = render_to_string(&app, 100, 30);
        assert!(screen.contains("#2 계획: Plan: 여행"), "{screen}");
        assert_eq!(state::TuiView::Cua.title(app.lang), "화면 조작");
        for (name, view) in [
            ("activity", state::TuiView::Tasks),
            ("memory", state::TuiView::Ontology),
            ("ontology", state::TuiView::Ontology),
            ("screen", state::TuiView::Cua),
            ("cua", state::TuiView::Cua),
        ] {
            assert_eq!(name.parse(), Ok(view));
        }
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
    fn the_answer_of_a_team_run_replaces_the_text_of_its_last_task() {
        let mut app = TuiApp::new(
            "jeo",
            true,
            ExecutionMode::Auto,
            ThinkingLevel::Auto,
            "global",
        );
        let mut t = sample_task(7, "Summary", TaskState::Done);
        t.result_text = Some("only the summary".to_string());
        app.replace_tasks(vec![t]);
        assert!(render_to_string(&app, 100, 30).contains("only the summary"));
        let answer = "All of it.\n\nNot finished:\n- Prices (@nubi): it failed.";
        app.team_answers.insert(7, answer.to_string());
        let rendered = render_to_string(&app, 100, 30);
        assert!(
            rendered.contains("- Prices (@nubi): it failed."),
            "{rendered}"
        );
        assert!(!rendered.contains("only the summary"), "{rendered}");
    }

    #[test]
    fn the_answer_comes_before_a_long_prompt_and_scrolling_stops_with_the_text() {
        let level = ThinkingLevel::Auto;
        let mut app = TuiApp::new("jeo", true, ExecutionMode::Auto, level, "global");
        let mut t = sample_task(31, "Summary: compare two laptops", TaskState::Done);
        let rules: Vec<String> = (1..=60).map(|n| format!("Instruction {n:02}.")).collect();
        t.prompt = rules.join("\n");
        t.result_text = Some("Take the light one.".to_string());
        t.execution_options.delegation = Some(DelegationProvenance {
            run_id: "run-1".to_string(),
            kind: DelegationTaskKind::Synthesis,
            item_ordinal: None,
        });
        app.replace_tasks(vec![t]);
        let screen = |app: &TuiApp| render_to_string(app, 80, 24);
        let first = screen(&app);
        let at = |text: &str| {
            first
                .find(text)
                .unwrap_or_else(|| panic!("{text}:\n{first}"))
        };
        assert!(at("Answer:") < at("Take the light one."));
        assert!(at("Take the light one.") < at("Prompt (JeoBts wrote it"));

        // No row is left out on the way down, and the last one stays on the screen.
        let mut seen = first.clone();
        for _ in 0..60 {
            app.handle_key(key(KeyCode::PageDown));
            seen += &screen(&app);
        }
        for rule in &rules {
            assert!(seen.contains(rule), "{rule}");
        }
        app.focus = state::FocusPane::Main;
        for _ in 0..100 {
            app.handle_key(key(KeyCode::Down));
        }
        let last = screen(&app);
        for rule in &rules[55..] {
            assert!(last.contains(rule), "{rule}:\n{last}");
        }
        app.handle_key(key(KeyCode::Up));
        assert!(!screen(&app).contains("Instruction 60."));

        app.body_scroll = 0;
        app.lang = state::TuiLang::Ko;
        let korean = screen(&app);
        for text in ["답변:", "JeoBts가 작성"] {
            assert!(korean.contains(text), "{korean}");
        }

        // A label is not cut off in a small window either.
        app.lang = state::TuiLang::En;
        let small = render_to_string(&app, 50, 24);
        for text in ["Prompt (JeoBts", "this step):"] {
            assert!(small.contains(text), "{small}");
        }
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

        // With nothing to disturb, a card of another program comes to the screen.
        app.replace_tasks(vec![sample_task(999, "Old one", TaskState::Done)]);
        (app.input, app.cursor_chars, last_seen) = (String::new(), 0, 0);
        assert!(sync_external_db_events(&home, &mut app, &mut last_seen).unwrap());
        assert_eq!(app.selected_task().map(|t| t.id), Some(nc.id));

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
                    remediation: Some("run jbs auth login claude".to_string()),
                    supports_chat: true,
                    supports_coding: true,
                    supports_model_discovery: false,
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
                qev_gateway_url: "http://127.0.0.1:8017".into(),
                bge_embed_url: "http://127.0.0.1:18018".into(),
                bge_reranker_url: "http://127.0.0.1:18019".into(),
                config_error: None,
                bulkhead_in_flight: false,
                bulkhead_in_flight_count: 0,
                bulkhead_max_in_flight: 2,
                bulkhead_high_waiters: 0,
                bulkhead_wait_cap_ms: 500,
                shed_count: 0,
                unreachable_count: 0,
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
                waiting: Vec::new(),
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
                driver_available: false,
                driver_name: "BrowserCdpDriver".into(),
                driver_binary: None,
                policy_guardrails: Vec::new(),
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
                qev_gateway_url: "http://127.0.0.1:8017".into(),
                bge_embed_url: "http://127.0.0.1:18018".into(),
                bge_reranker_url: "http://127.0.0.1:18019".into(),
                config_error: None,
                bulkhead_in_flight: false,
                bulkhead_in_flight_count: 0,
                bulkhead_max_in_flight: 2,
                bulkhead_high_waiters: 0,
                bulkhead_wait_cap_ms: 500,
                shed_count: 0,
                unreachable_count: 0,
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
                waiting: Vec::new(),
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
                driver_available: false,
                driver_name: "BrowserCdpDriver".into(),
                driver_binary: None,
                policy_guardrails: Vec::new(),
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
                supports_api_key: true,
                supports_keyless_local: false,
                availability_reason: Some("stored key".into()),
                models: vec!["gpt-custom-tui".into()],
                updated_at: None,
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
                supports_api_key: false,
                supports_keyless_local: true,
                availability_reason: Some("reachable".into()),
                models: vec!["llama3.2".into()],
                updated_at: None,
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
            screen.contains("/login"),
            "must advertise /login hint:\n{screen}"
        );
        app.agent_cursor = 1;
        let api_screen = render_to_string(&app, 80, 24);
        assert!(
            api_screen.contains("jbs provider set"),
            "must show CLI hint when API row is selected:\n{api_screen}"
        );

        // /api <provider> --flags emits ConfigureProvider; /provider test claude routes to claude-cli
        app.handle_key(key(KeyCode::Esc));
        for ch in "/api llama-cpp --local --model qwen-7b".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![TuiAction::ConfigureProvider {
                provider: "llama-cpp".into(),
                model: Some("qwen-7b".into()),
                auth_source: Some(jeo_bot_types::ApiAuthSource::Local),
                api_key: None,
                api_key_env: None,
                base_url: None,
                sync_router: false,
            }]
        );
        for ch in "/provider test claude".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![TuiAction::TestProvider {
                provider: "claude-cli".into(),
            }]
        );
    }

    #[test]
    fn tui_view5_scrolls_all_7_oauth_and_7_api_local_rows_at_80x24_and_110x30() {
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
                    let is_local = jeo_bot_types::is_local_api_provider(name);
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
                        supports_api_key: jeo_bot_types::provider_supports_api_key(name),
                        supports_keyless_local: jeo_bot_types::provider_supports_keyless_local(
                            name,
                        ),
                        availability_reason: None,
                        models: vec![jeo_bot_types::api_provider_default_model(name).into()],
                        updated_at: None,
                    }
                })
                .collect();

        app.apply_providers_snapshot(snap, api_providers, None);
        app.switch_view(state::TuiView::AgentsJev);

        let oauth_count = jeo_bot_types::CliAgentKind::ALL.len();
        let total_rows = oauth_count + jeo_bot_types::API_PROVIDER_NAMES.len();
        for (w, h) in [(80u16, 24u16), (110u16, 30u16)] {
            app.agent_cursor = 0;
            let mut seen_providers = std::collections::BTreeSet::new();
            let mut saw_cli_hint = false;
            for step in 0..total_rows {
                let screen = render_to_string(&app, w, h);
                if screen.contains("jbs provider set") {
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

        // Pressing Enter on available API row (openai, idx oauth_count) emits SelectProvider without panicking.
        app.agent_cursor = oauth_count;
        let acts = app.handle_key(key(KeyCode::Enter));
        assert_eq!(
            acts,
            vec![TuiAction::SelectProvider {
                provider: "openai".into(),
                model: Some("gpt-4o-mini".into()),
            }]
        );
        // Pressing Enter on unavailable API row (anthropic, idx oauth_count + 1) opens ProviderConfig modal.
        app.agent_cursor = oauth_count + 1;
        let acts2 = app.handle_key(key(KeyCode::Enter));
        assert!(acts2.is_empty());
        assert!(matches!(
            app.modal,
            state::ActiveModal::ProviderConfig(ref cfg) if cfg.provider == "anthropic"
        ));
    }

    #[test]
    fn tui_login_api_logout_and_masked_provider_config_modal() {
        let mut app = TuiApp::new(
            "secretary",
            true,
            ExecutionMode::Router {
                profile: RouterProfile::Default,
            },
            ThinkingLevel::Auto,
            "global",
        );

        // /login opens LoginMenu with all 7 OAuth + 7 API/Local providers
        for ch in "/login".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        assert!(app.handle_key(key(KeyCode::Enter)).is_empty());
        match &app.modal {
            state::ActiveModal::LoginMenu { items, .. } => {
                assert_eq!(
                    items.len(),
                    jeo_bot_types::CliAgentKind::ALL.len()
                        + jeo_bot_types::API_PROVIDER_NAMES.len()
                );
                assert!(items.iter().any(|i| i.id == "llama-cpp"));
                assert!(items.iter().any(|i| i.id == "vllm"));
            }
            other => panic!("expected LoginMenu, got {other:?}"),
        }
        let login_screen = render_to_string(&app, 80, 24);
        assert!(login_screen.contains("/login"), "{login_screen}");
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.modal, state::ActiveModal::None);

        // /login claude emits LoginAgent
        for ch in "/login claude".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![TuiAction::LoginAgent {
                agent: jeo_bot_types::CliAgentKind::Claude,
                device_auth: false,
            }]
        );

        // /login llama-cpp, /login vllm, /api openai prefill defaults
        for (cmd, expected_prov, expected_url) in [
            ("/login llama-cpp", "llama-cpp", "http://127.0.0.1:8080/v1"),
            ("/login vllm", "vllm", "http://127.0.0.1:8000/v1"),
            ("/api openai", "openai", "https://api.openai.com/v1"),
        ] {
            for ch in cmd.chars() {
                app.handle_key(key(KeyCode::Char(ch)));
            }
            assert!(app.handle_key(key(KeyCode::Enter)).is_empty());
            match &app.modal {
                state::ActiveModal::ProviderConfig(cfg) => {
                    assert_eq!(cfg.provider, expected_prov);
                    assert_eq!(cfg.base_url, expected_url);
                }
                other => panic!("expected ProviderConfig for {cmd}, got {other:?}"),
            }
            app.handle_key(key(KeyCode::Esc));
        }

        // Entering an API key masks display, redacts Debug, emits ConfigureProvider, and wipes buffer
        let raw_secret = "sk-proj-TUIMODALSECRET777666555";
        for ch in "/api openai".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Tab)); // AuthSource -> ApiKey
        for ch in raw_secret.chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        let cfg_screen = render_to_string(&app, 80, 24);
        assert!(!cfg_screen.contains(raw_secret), "secret leaked in TUI!");
        assert!(!cfg_screen.contains("TUIMODALSECRET"));
        assert!(cfg_screen.contains("*****"), "{cfg_screen}");
        let dbg_modal = format!("{:?}", app.modal);
        assert!(!dbg_modal.contains(raw_secret));
        assert!(dbg_modal.contains("[REDACTED]"));

        let save_acts = app.handle_key(ctrl('s'));
        assert_eq!(save_acts.len(), 1);
        let dbg_action = format!("{:?}", save_acts[0]);
        assert!(!dbg_action.contains(raw_secret));
        assert!(dbg_action.contains("[REDACTED]"));
        match &save_acts[0] {
            TuiAction::ConfigureProvider {
                provider,
                api_key,
                sync_router,
                ..
            } => {
                assert_eq!(provider, "openai");
                assert_eq!(api_key.as_deref(), Some(raw_secret));
                assert!(*sync_router);
            }
            other => panic!("expected ConfigureProvider, got {other:?}"),
        }
        if let state::ActiveModal::ProviderConfig(ref cfg) = app.modal {
            assert!(cfg.api_key_buf.is_empty(), "api_key_buf must be wiped");
        }
        app.handle_key(key(KeyCode::Esc));

        // /provider set rejects raw secret flag without echoing
        for ch in format!("/provider set openai --api-key {raw_secret}").chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        assert!(app.handle_key(key(KeyCode::Enter)).is_empty());
        assert!(app
            .notice
            .as_deref()
            .is_some_and(|n| !n.contains(raw_secret) && !n.contains("TUIMODALSECRET")));

        // /provider set vllm non-secret flags emit ConfigureProvider
        for ch in
            "/provider set vllm --base-url http://127.0.0.1:8000/v1 --model Qwen/Qwen2.5-Coder-32B-Instruct --local"
                .chars()
        {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![TuiAction::ConfigureProvider {
                provider: "vllm".into(),
                model: Some("Qwen/Qwen2.5-Coder-32B-Instruct".into()),
                auth_source: Some(jeo_bot_types::ApiAuthSource::Local),
                api_key: None,
                api_key_env: None,
                base_url: Some("http://127.0.0.1:8000/v1".into()),
                sync_router: false,
            }]
        );

        // /provider test llama-cpp emits TestProvider
        for ch in "/provider test llama-cpp".chars() {
            app.handle_key(key(KeyCode::Char(ch)));
        }
        assert_eq!(
            app.handle_key(key(KeyCode::Enter)),
            vec![TuiAction::TestProvider {
                provider: "llama-cpp".into(),
            }]
        );
    }
}
