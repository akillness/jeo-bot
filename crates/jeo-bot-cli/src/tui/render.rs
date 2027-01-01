use super::confirm_card::{barred, wrap, ConfirmCard};
use super::state::{
    matching_slash_commands, thinking_level_detail, ActiveModal, BodySeen, FocusPane,
    LoginMenuItem, ProviderConfigField, ProviderConfigModal, TaskFilter, TuiApp, TuiLang, TuiView,
};
use super::words::{agent_word, jev_mode_word, provider_word, state_word, step_word, title_word};
use crate::team_chat::answer_words;
use jeo_bot_policy::{clean_written_text, redact_secrets, strip_ansi_bidi_and_controls};
use jeo_bot_types::{
    home_as_tilde, redact_workspace_display, sanitize_agent_text, AgentRole, TaskEventRecord,
    TaskRecord, TaskState, ThinkingLevel,
};
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};
use ratatui::Frame;
use std::io::IsTerminal;

const MAX_VISIBLE_EVENTS: usize = 5;
const MAX_PALETTE_ROWS: usize = 6;

pub fn sanitize_tui_text(s: &str) -> String {
    let stripped = strip_ansi_bidi_and_controls(s);
    let redacted = redact_secrets(&stripped).text;
    let masked = sanitize_agent_text(&redacted);
    sanitize_terminal_text(&masked)
}

/// Text that somebody wrote and that the owner has to be able to read in full, such as a prompt
/// or the question of a card: every word stays, also inside a terminal escape sequence, and no
/// character is left that moves the cursor, turns the direction or cannot be seen.
pub fn written_text(s: &str) -> String {
    home_as_tilde(&clean_written_text(s)).replace('\t', "  ")
}

/// Stands before text that other people may have written.
const BAR: &str = "  | ";

/// `label`, and behind it text that other people may have written: the question of a card, an
/// event or an error. Every row after the first one stands behind a bar, so that this text cannot
/// pass for the answers below it.
pub fn question_text(label: &str, text: &str) -> String {
    quoted(label, text, terminal_columns())
}

/// How wide the window is that stdout goes to; 0 when it goes elsewhere.
pub fn terminal_columns() -> u16 {
    match std::io::stdout().is_terminal() {
        true => crossterm::terminal::size().map_or(0, |(columns, _)| columns),
        false => 0,
    }
}

/// The same in a window of so many `columns`, which would else break a long line without a bar.
/// With 0 only the line breaks of the text count.
pub fn quoted(label: &str, text: &str, columns: u16) -> String {
    let width = match usize::from(columns).saturating_sub(BAR.len()) {
        0 => usize::MAX,
        width => width,
    };
    let rows = wrap(&format!("{label}{}", written_text(text)), width);
    rows.join(&format!("\n{BAR}"))
}

/// The first line of an event. More of it is in the question or the error of the task.
pub fn first_line(message: &str) -> String {
    let text = written_text(message);
    sanitize_tui_text(text.lines().next().unwrap_or_default())
}

/// The title or the prompt of a task: whole while the task waits for the owner's OK.
fn text_of(task: &TaskRecord, text: &str) -> String {
    match task.state {
        TaskState::NeedsConfirm => written_text(text),
        _ => sanitize_tui_text(text),
    }
}

pub fn draw(frame: &mut Frame<'_>, app: &TuiApp) {
    let area = frame.area();
    app.confirm_seen.take();
    let show_palette = app.input.starts_with('/') && app.modal == ActiveModal::None;
    let slash_matches = if show_palette {
        matching_slash_commands(&app.input)
    } else {
        Vec::new()
    };

    let mut vertical_constraints = vec![
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Min(5),
    ];
    if !slash_matches.is_empty() {
        let rows = slash_matches.len().min(MAX_PALETTE_ROWS) as u16;
        vertical_constraints.push(Constraint::Length(rows.saturating_add(2)));
    }
    vertical_constraints.push(Constraint::Length(3));

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints(vertical_constraints)
        .split(area);

    draw_header(frame, chunks[0], app);
    draw_tab_bar(frame, chunks[1], app);

    let middle = chunks[2];
    match app.active_view {
        TuiView::Chat => {
            let left_width = compute_sidebar_width(middle.width);
            let panes = Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Length(left_width), Constraint::Min(10)])
                .split(middle);
            draw_sidebar(frame, panes[0], app);
            draw_main(frame, panes[1], app);
        }
        TuiView::Tasks => draw_tasks_view(frame, middle, app),
        TuiView::Skills => draw_skills_view(frame, middle, app),
        TuiView::Ontology => draw_ontology_view(frame, middle, app),
        TuiView::AgentsJev => draw_agents_jev_view(frame, middle, app),
        TuiView::Cua => draw_cua_view(frame, middle, app),
    }

    let input_area = if !slash_matches.is_empty() {
        draw_slash_palette(frame, chunks[3], &slash_matches);
        chunks[4]
    } else {
        chunks[3]
    };

    draw_input(frame, input_area, app);

    match &app.modal {
        ActiveModal::None => {}
        ActiveModal::ModelPicker { items, selected } => {
            draw_model_picker(frame, area, app, items, *selected);
        }
        ActiveModal::ThinkingPicker { selected } => {
            draw_thinking_picker(frame, area, app, *selected);
        }
        ActiveModal::LoginMenu { items, selected } => {
            draw_login_menu(frame, area, items, *selected);
        }
        ActiveModal::ProviderConfig(cfg) => {
            draw_provider_config_modal(frame, area, cfg);
        }
    }
}

fn draw_tab_bar(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let mut spans = Vec::new();
    let waiting = app.counts.needs_confirm;
    let badge = |view| match (view, waiting) {
        (TuiView::Tasks, 1..) => format!("({waiting})"),
        _ => String::new(),
    };
    let label = |view: TuiView| {
        let (at, name) = (view.index(), view.title(app.lang));
        format!(" [{at}] {name}{} ", badge(view))
    };
    let width: usize = TuiView::ALL
        .map(|v| Span::raw(label(v)).width() + 1)
        .iter()
        .sum();
    let compact = width > usize::from(area.width) + 1;
    for (i, view) in TuiView::ALL.iter().copied().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ", Style::default()));
        }
        let active = view == app.active_view;
        let label = match compact {
            false => label(view),
            true => {
                let (at, name) = (view.index(), view.short_title(app.lang));
                format!(" [{at}]{name}{} ", badge(view))
            }
        };
        let style = if active {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD)
        } else if view == TuiView::Tasks && waiting > 0 {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };
        spans.push(Span::styled(label, style));
    }
    let bar = Paragraph::new(Line::from(spans));
    frame.render_widget(bar, area);
}

fn scroll_offset_for_row(selected_line: usize, viewport_height: u16, total_lines: usize) -> u16 {
    let vh = viewport_height as usize;
    if vh == 0 || total_lines <= vh {
        return 0;
    }
    let max_scroll = total_lines.saturating_sub(vh);
    if selected_line >= vh {
        (selected_line + 1 - vh).min(max_scroll) as u16
    } else {
        0
    }
}

fn compute_sidebar_width(total_width: u16) -> u16 {
    if total_width < 40 {
        return total_width / 2;
    }
    let preferred = ((u32::from(total_width) * 34) / 100) as u16;
    let max_allowed = total_width.saturating_sub(24).max(20);
    preferred.max(28).min(max_allowed)
}

fn pane_border_style(focused: bool) -> Style {
    if focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    }
}

/// How many tasks there are of each kind, in words or, without room, in the letters R, C and D.
fn count_spans(app: &TuiApp, words: bool, failed: bool) -> Vec<Span<'static>> {
    let word = |state| state_word(state, app.lang, true);
    let bold = |color| Style::default().fg(color).add_modifier(Modifier::BOLD);
    let waiting = match app.counts.needs_confirm {
        0 => Style::default(),
        _ => bold(Color::Yellow),
    };
    let counts = &app.counts;
    if !words {
        let (r, c, d) = (counts.running, counts.needs_confirm, counts.done);
        return vec![Span::styled(format!("R:{r} C:{c} D:{d}"), waiting)];
    }
    let mut spans = Vec::new();
    let kinds = [
        (
            TaskState::Running,
            counts.running,
            Style::default().fg(Color::Cyan),
        ),
        (TaskState::NeedsConfirm, counts.needs_confirm, waiting),
        (
            TaskState::Done,
            counts.done,
            Style::default().fg(Color::Green),
        ),
        (
            TaskState::Failed,
            counts.failed,
            Style::default().fg(Color::Red),
        ),
    ];
    for (state, n, style) in kinds {
        if state == TaskState::Failed && (n == 0 || !failed) {
            continue;
        }
        if !spans.is_empty() {
            spans.push(Span::raw(" · "));
        }
        spans.push(Span::styled(format!("{} {n}", word(state)), style));
    }
    spans
}

/// What is in the memory of the bot, when there is something.
fn memory_words(app: &TuiApp) -> Option<String> {
    let (lines, notes) = (app.memory_core_lines, app.memory_recall_count);
    (lines > 0 || notes > 0).then(|| {
        app.lang.pick(
            format!("Memory: {lines} lines, {notes} notes"),
            format!("기억: {lines}줄, 메모 {notes}개"),
        )
    })
}

fn draw_header(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let inner_w = area.width.saturating_sub(2) as usize;
    let bar = || Span::styled(" | ", Style::default().fg(Color::DarkGray));
    let bold = |color| Style::default().fg(color).add_modifier(Modifier::BOLD);
    let width = |spans: &[Span<'_>]| spans.iter().map(Span::width).sum::<usize>();
    let row = |mode: String, counts: Vec<Span<'static>>, memory: Option<String>| {
        let mut spans = vec![Span::styled(
            format!("@{}", app.active_bot),
            bold(Color::Cyan),
        )];
        if app.dry_run {
            spans.push(Span::styled(" [dry-run]", bold(Color::Yellow)));
        }
        if app.role == AgentRole::Coding {
            spans.push(Span::styled(" [code]", bold(Color::Blue)));
        }
        spans.push(bar());
        spans.push(Span::styled(mode, Style::default().fg(Color::Green)));
        spans.push(bar());
        let think = format!("think:{}", app.thinking);
        spans.push(Span::styled(think, Style::default().fg(Color::Magenta)));
        spans.push(bar());
        spans.extend(counts);
        if let Some(memory) = memory {
            spans.push(bar());
            spans.push(Span::raw(memory));
        }
        spans
    };
    let mode = app.mode.to_string();
    // The most that fits: first the memory goes, then what failed, then the words of the counts.
    let spans = [(true, true), (true, false), (false, false)]
        .into_iter()
        .map(|(failed, memory)| {
            let memory = memory_words(app).filter(|_| memory);
            row(mode.clone(), count_spans(app, true, failed), memory)
        })
        .find(|spans| width(spans) <= inner_w)
        .unwrap_or_else(|| {
            let counts = || count_spans(app, false, false);
            let rest = width(&row(String::new(), counts(), None));
            let room = inner_w.saturating_sub(rest).max(6);
            row(truncate_width(&mode, room), counts(), None)
        });

    let mascot_glyph = if app.counts.needs_confirm > 0 {
        ("🦞 !", Color::Yellow)
    } else if app.counts.running > 0 {
        ("🦞 ⠋", Color::LightRed)
    } else if app.counts.failed > 0 {
        ("🦞 ×", Color::Red)
    } else {
        ("🦞 ●", Color::LightRed)
    };
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .title_top(Line::from(vec![
            Span::styled(" JeoBts ", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(
                format!("{} ", mascot_glyph.0),
                Style::default()
                    .fg(mascot_glyph.1)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("({}) ", app.thinking_source),
                Style::default().fg(Color::DarkGray),
            ),
        ]));

    if let Some(notice) = &app.notice {
        let max_notice = area.width.saturating_sub(4) as usize;
        let clipped = truncate_width(&sanitize_tui_text(notice), max_notice);
        block = block.title_bottom(Line::from(Span::styled(
            format!(" {clipped} "),
            Style::default().fg(Color::Yellow),
        )));
    }

    let header = Paragraph::new(Line::from(spans)).block(block);
    frame.render_widget(header, area);
}

fn draw_sidebar(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let focused = app.focus == FocusPane::Sidebar && app.modal == ActiveModal::None;
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(focused))
        .title(format!(
            " {} ({}) ",
            app.lang.pick("Tasks", "작업"),
            app.tasks.len()
        ));

    if app.tasks.is_empty() {
        let empty = Paragraph::new(app.lang.pick(
            "No tasks yet.\nWrite to the bot below.",
            "아직 작업이 없습니다.\n아래에 메시지를 쓰세요.",
        ))
        .wrap(Wrap { trim: false })
        .style(Style::default().fg(Color::DarkGray))
        .block(block);
        frame.render_widget(empty, area);
        return;
    }

    let inner_width = area.width.saturating_sub(4) as usize;
    let spinner = app.spinner_char();
    let items: Vec<ListItem<'_>> = app
        .tasks
        .iter()
        .map(|task| render_task_row(task, app.lang, spinner, inner_width))
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_symbol("▸ ")
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD));

    let mut state = ListState::default();
    state.select(Some(
        app.selected_task_idx.min(app.tasks.len().saturating_sub(1)),
    ));
    frame.render_stateful_widget(list, area, &mut state);
}

/// From so many columns a row of the list has room for the full word of its state.
const FULL_WORD_COLUMNS: usize = 34;

fn render_task_row(
    task: &TaskRecord,
    lang: TuiLang,
    spinner: char,
    inner_width: usize,
) -> ListItem<'static> {
    let id_text = format!("#{} ", task.id);
    let spin_text = if task.state == TaskState::Running {
        format!("{spinner} ")
    } else {
        String::new()
    };
    let pill_text = state_word(task.state, lang, inner_width >= FULL_WORD_COLUMNS);
    let prefix_width = Span::raw(&id_text).width()
        + Span::raw(&spin_text).width()
        + Span::raw(pill_text).width()
        + 1;
    let title_budget = inner_width.saturating_sub(prefix_width);
    let title = truncate_width(&text_of(task, &title_word(task, lang)), title_budget);

    let line1 = Line::from(vec![
        Span::styled(id_text, Style::default().add_modifier(Modifier::BOLD)),
        Span::styled(spin_text, Style::default().fg(Color::Cyan)),
        Span::styled(pill_text, state_pill_style(task.state)),
        Span::raw(" "),
        Span::raw(title),
    ]);

    let route_label = task
        .route_summary
        .clone()
        .or_else(|| {
            task.provider.as_ref().map(|prov| {
                let model = task.model.as_deref().unwrap_or("default");
                format!("{prov}/{model}")
            })
        })
        .unwrap_or_else(|| task.mode.clone());

    let fallback_text = if task.fallback_count > 0 {
        format!(" ↺{}", task.fallback_count)
    } else {
        String::new()
    };
    let latency_text = task
        .latency_ms
        .map_or_else(String::new, |ms| format!(" {ms}ms"));

    let tail_width = Span::raw(&fallback_text).width() + Span::raw(&latency_text).width() + 2;
    let route_budget = inner_width.saturating_sub(tail_width);
    let clipped_route = truncate_width(&sanitize_tui_text(&route_label), route_budget);

    let mut meta_spans = vec![Span::styled(
        format!("  {clipped_route}"),
        Style::default().fg(Color::DarkGray),
    )];
    if !fallback_text.is_empty() {
        meta_spans.push(Span::styled(
            fallback_text,
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        ));
    }
    if !latency_text.is_empty() {
        meta_spans.push(Span::styled(
            latency_text,
            Style::default().fg(Color::DarkGray),
        ));
    }

    ListItem::new(vec![line1, Line::from(meta_spans)])
}

fn state_pill_style(state: TaskState) -> Style {
    match state {
        TaskState::Running => Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
        TaskState::NeedsConfirm => Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
        TaskState::Queued => Style::default().fg(Color::Gray),
        TaskState::Done => Style::default()
            .fg(Color::Green)
            .add_modifier(Modifier::BOLD),
        TaskState::Failed => Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        TaskState::Cancelled => Style::default().fg(Color::DarkGray),
    }
}

fn draw_main(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let focused = app.focus == FocusPane::Main && app.modal == ActiveModal::None;
    let Some(task) = app.selected_task() else {
        let block = Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(pane_border_style(focused))
            .title(format!(" {} ", TuiView::Chat.title(app.lang)));
        let welcome = Paragraph::new(app.lang.pick(
            "Write to the bot below and press Enter.\n\
             Ctrl+M chooses the AI, Ctrl+T how long it thinks, and / shows the commands.",
            "아래에 메시지를 쓰고 Enter를 누르세요.\n\
             Ctrl+M은 AI 선택, Ctrl+T는 생각하는 정도, /는 명령 목록입니다.",
        ))
        .wrap(Wrap { trim: false })
        .style(Style::default().fg(Color::DarkGray))
        .block(block);
        frame.render_widget(welcome, area);
        return;
    };
    if let Some((_, card)) = app.team_card.as_ref().filter(|(id, _)| *id == task.id) {
        return draw_team_card(frame, area, app, task, card);
    }

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(focused))
        .title(format!(
            " {} #{} · {} ",
            app.lang.pick("Task", "작업"),
            task.id,
            state_word(task.state, app.lang, true)
        ));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height == 0 || inner.width == 0 {
        return;
    }

    let events = app
        .task_events
        .get(&task.id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let header_h = if task.thinking_note.is_some() { 3 } else { 2 };
    let card = (task.state == TaskState::NeedsConfirm)
        .then(|| ConfirmCard::new(task, app.confirm_cursor, inner.width));
    let room = inner.height.saturating_sub(header_h);
    let confirm_h = card.as_ref().map_or(0, |c| c.height(room));
    let events_h = if events.is_empty() || inner.height < 10 {
        0
    } else {
        (events.len().min(MAX_VISIBLE_EVENTS) as u16).saturating_add(2)
    };
    // The card comes first; what is left goes to the text of the task, then to the events.
    let events_h = events_h * u16::from(card.is_none() || room > confirm_h + events_h);

    let mut constraints = vec![Constraint::Length(header_h)];
    if confirm_h > 0 {
        constraints.push(Constraint::Length(confirm_h));
    }
    constraints.push(Constraint::Min(u16::from(card.is_none())));
    if events_h > 0 {
        constraints.push(Constraint::Length(events_h));
    }

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(inner);

    let mut idx = 0;
    draw_answer_header(frame, sections[idx], task, app.lang);
    idx += 1;

    if let Some(card) = card.filter(|_| confirm_h > 0) {
        card.draw(frame, sections[idx], app);
        idx += 1;
    }

    draw_task_body(frame, sections[idx], task, app);
    idx += 1;

    if events_h > 0 {
        draw_event_log(frame, sections[idx], events, app.lang);
    }
}

/// The open team runs take the whole pane: the task behind them has a long prompt that JeoBts
/// wrote, and the owner has to see what to decide.
fn draw_team_card(frame: &mut Frame<'_>, area: Rect, app: &TuiApp, task: &TaskRecord, card: &str) {
    let focused = app.focus == FocusPane::Main && app.modal == ActiveModal::None;
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(focused))
        .title(match app.lang {
            TuiLang::En => " Team ",
            TuiLang::Ko => " 팀 ",
        });
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let confirm = (task.state == TaskState::NeedsConfirm)
        .then(|| ConfirmCard::new(task, app.confirm_cursor, inner.width));
    let confirm_h = confirm.as_ref().map_or(0, |c| c.height(inner.height));
    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(confirm_h)])
        .split(inner);
    let lines = card.lines().flat_map(|line| {
        let run = !line.starts_with(' ');
        let style = Style::default().add_modifier(if run {
            Modifier::BOLD
        } else {
            Modifier::empty()
        });
        let width = usize::from(sections[0].width);
        let rows = match line.strip_prefix(BAR) {
            Some(quote) => barred(&written_text(quote), width.saturating_sub(2))
                .map(|row| format!("  {row}"))
                .collect(),
            None => wrap(&written_text(line), width),
        };
        rows.into_iter()
            .map(move |row| Line::from(Span::styled(row, style)))
    });
    draw_scrolled(frame, sections[0], app, lines.collect());
    if let Some(confirm) = confirm.filter(|_| confirm_h > 0) {
        confirm.draw(frame, sections[1], app);
    }
}

fn draw_answer_header(frame: &mut Frame<'_>, area: Rect, task: &TaskRecord, lang: TuiLang) {
    let thinking = task.effective_thinking.unwrap_or(task.requested_thinking);
    let mut parts = vec![task.mode.clone()];
    if let Some(provider) = &task.provider {
        parts.push(match &task.model {
            Some(model) => format!("{provider}/{model}"),
            None => provider.clone(),
        });
    }
    parts.push(format!("think:{thinking}"));
    if let Some(ms) = task.latency_ms {
        parts.push(format!("{ms}ms"));
    }
    if task.fallback_count > 0 {
        let what = lang.pick("changes to another AI", "다른 AI로 바꾼 횟수");
        parts.push(format!("{what}: {}", task.fallback_count));
    }

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!("#{} ", task.id),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                text_of(task, &title_word(task, lang)),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            sanitize_tui_text(&parts.join(" | ")),
            Style::default().fg(Color::DarkGray),
        )),
    ];

    if let Some(note) = &task.thinking_note {
        lines.push(Line::from(Span::styled(
            format!(
                "{} {}",
                lang.pick("note:", "참고:"),
                sanitize_tui_text(note)
            ),
            Style::default().fg(Color::Yellow),
        )));
    }

    frame.render_widget(Paragraph::new(lines), area);
}

/// What came of a task, and then what was asked: a prompt can be longer than the screen.
fn draw_task_body(frame: &mut Frame<'_>, area: Rect, task: &TaskRecord, app: &TuiApp) {
    let say = |en: &str, ko: &str| app.lang.pick(en, ko).to_string();
    let rows_in = |text: &str, style: Style| {
        let rows = wrap(&sanitize_tui_text(text), usize::from(area.width));
        rows.into_iter()
            .map(move |row| Line::from(Span::styled(row, style)))
    };
    let rows_of = |text: &str| rows_in(text, Style::default());
    let plain = |text: String, color| rows_in(&text, Style::default().fg(color));
    let label = |text: String, color| {
        let style = Style::default().fg(color).add_modifier(Modifier::BOLD);
        rows_in(&text, style)
    };

    let mut lines = Vec::new();
    let team_answer = app.team_answers.get(&task.id);
    if let Some(answer) = team_answer.or(task.result_text.as_ref()) {
        lines.extend(label(say("Answer:", "답변:"), Color::Green));
        // The text of a part of the team starts with words that JeoBts wrote for the AI.
        let part = task.execution_options.delegation.is_some();
        let sample = task.dry_run && part && team_answer.is_none();
        lines.extend(rows_of(answer_words(answer, sample, app.lang)));
    } else if let Some(error) = &task.error_text {
        lines.extend(label(say("Error:", "오류:"), Color::Red));
        let rows = barred(&sanitize_tui_text(error), usize::from(area.width));
        lines.extend(rows.map(Line::from));
    } else if task.state == TaskState::Running {
        let stage = match task.stage.as_str() {
            "" => "running",
            stage => stage,
        };
        let stage = step_word(stage, app.lang);
        let line = format!("{} {} {stage}", app.spinner_char(), say("Step:", "단계:"));
        lines.extend(plain(line, Color::Cyan));
    } else if task.state == TaskState::Queued {
        let line = state_word(task.state, app.lang, true).to_string();
        lines.extend(plain(line, Color::DarkGray));
    } else if task.state == TaskState::Cancelled {
        lines.extend(plain(
            say("This task was stopped.", "멈춘 작업입니다."),
            Color::DarkGray,
        ));
    }
    if !lines.is_empty() {
        lines.push(Line::from(""));
    }

    if let Some(ws) = &task.execution_options.workspace_override {
        let line = format!(
            "{} {}",
            say("Workspace:", "작업 폴더:"),
            redact_workspace_display(ws)
        );
        lines.extend(plain(line, Color::DarkGray));
    }
    let prompt = if task.execution_options.delegation.is_some() {
        say(
            "Prompt (JeoBts wrote it for this step):",
            "프롬프트 (이 단계를 위해 JeoBts가 작성):",
        )
    } else {
        say("Prompt:", "프롬프트:")
    };
    lines.extend(label(prompt, Color::Cyan));
    if task.prompt.is_empty() {
        lines.extend(plain(say("(empty)", "(비어 있음)"), Color::DarkGray));
    } else {
        let rows = barred(&text_of(task, &task.prompt), usize::from(area.width));
        lines.extend(rows.map(Line::from));
    }
    draw_scrolled(frame, area, app, lines);
}

/// The text of the main pane from the row the owner has scrolled to. It stops at the last row.
fn draw_scrolled(frame: &mut Frame<'_>, area: Rect, app: &TuiApp, lines: Vec<Line<'_>>) {
    let page = usize::from(area.height);
    let end = u16::try_from(lines.len().saturating_sub(page)).unwrap_or(u16::MAX);
    app.body_seen.set(BodySeen {
        end,
        page: area.height,
    });
    let from = usize::from(app.body_scroll.min(end));
    let shown: Vec<Line<'_>> = lines.into_iter().skip(from).take(page).collect();
    frame.render_widget(Paragraph::new(shown), area);
}

fn draw_event_log(frame: &mut Frame<'_>, area: Rect, events: &[TaskEventRecord], lang: TuiLang) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(lang.pick(" Steps ", " 단계 "));

    let start = events.len().saturating_sub(MAX_VISIBLE_EVENTS);
    let lines: Vec<Line<'_>> = events[start..]
        .iter()
        .map(|ev| {
            let label = ev.stage.as_deref().unwrap_or(&ev.event_kind);
            let is_fallback = ev.event_kind.contains("fallback")
                || ev.stage.as_deref().is_some_and(|s| s.contains("fallback"))
                || ev.message.to_ascii_lowercase().contains("fallback");
            let msg_style = if is_fallback {
                Style::default().fg(Color::Yellow)
            } else {
                Style::default().fg(Color::Gray)
            };
            let label = format!("[{}] ", step_word(&sanitize_tui_text(label), lang));
            // One row each: a long one would go on in the next row and look like another event.
            let room = usize::from(area.width).saturating_sub(2 + Span::raw(&label).width());
            Line::from(vec![
                Span::styled(label, Style::default().fg(Color::DarkGray)),
                Span::styled(truncate_width(&first_line(&ev.message), room), msg_style),
            ])
        })
        .collect();

    frame.render_widget(Paragraph::new(lines).block(block), area);
}

fn draw_tasks_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(2), Constraint::Min(3)])
        .split(area);
    let compact = area.width < 100;
    let mut filter_spans = Vec::new();
    for flt in [
        TaskFilter::All,
        TaskFilter::NeedsConfirm,
        TaskFilter::Running,
        TaskFilter::Done,
    ] {
        let active = flt == app.task_filter;
        let style = if active {
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Color::Gray)
        };
        filter_spans.push(Span::styled(format!(" {} ", flt.label(app.lang)), style));
        filter_spans.push(Span::raw(" "));
    }
    let hint = match (app.lang, compact) {
        (TuiLang::Ko, true) => "[r]갱신 [F]대체 [s]스킵 [p]정지 [x]취소",
        (TuiLang::Ko, false) => "[f]필터 [1-3]승인 [r]재시도 [F]대체 [s]건너뜀 [p]일시정지 [x]취소",
        (TuiLang::En, true) => "[r]Retry [F]Fall [s]Skip [p]Pause [x]Cancel [f]Flt",
        (TuiLang::En, false) => "[f]Filter [1-3]OK [r]Retry [F]Fallback [s]Skip [p]Pause [x]Cancel",
    };
    filter_spans.push(Span::styled(hint, Style::default().fg(Color::DarkGray)));
    let filter_bar = Paragraph::new(Line::from(filter_spans)).block(
        Block::default()
            .borders(Borders::BOTTOM)
            .border_style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(filter_bar, chunks[0]);

    let left_w = compute_sidebar_width(chunks[1].width);
    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(left_w), Constraint::Min(10)])
        .split(chunks[1]);

    let filtered = app.filtered_tasks();
    let title = format!(" {} ({}) ", TuiView::Tasks.title(app.lang), filtered.len());
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(title);
    if filtered.is_empty() {
        let msg = if app.lang == TuiLang::Ko {
            "표시할 작업이 없습니다."
        } else {
            "No tasks match this filter."
        };
        frame.render_widget(
            Paragraph::new(msg)
                .style(Style::default().fg(Color::DarkGray))
                .block(block),
            panes[0],
        );
    } else {
        let inner_w = panes[0].width.saturating_sub(4) as usize;
        let items: Vec<ListItem<'_>> = filtered
            .iter()
            .map(|t| render_task_row(t, app.lang, app.spinner_char(), inner_w))
            .collect();
        let list = List::new(items)
            .block(block)
            .highlight_symbol("▸ ")
            .highlight_style(Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD));
        let mut st = ListState::default();
        let idx = app.tasks_view_idx.min(filtered.len().saturating_sub(1));
        st.select(Some(idx));
        frame.render_stateful_widget(list, panes[0], &mut st);
    }
    draw_main(frame, panes[1], app);
}

fn draw_skills_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = if app.lang == TuiLang::Ko {
        " 스킬 — [a] 승인 · [d] 거절 · [u] 복원 · [r] 새로고침 "
    } else {
        " Skills — [a] Approve · [d] Reject · [u] Restore · [r] Refresh "
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(truncate_width(title, area.width.saturating_sub(2) as usize));

    let Some(ov) = app.evolve_overview.as_ref() else {
        let msg = if app.lang == TuiLang::Ko {
            "불러오는 중..."
        } else {
            "Loading..."
        };
        frame.render_widget(Paragraph::new(msg).block(block), area);
        return;
    };

    let mut lines: Vec<Line<'_>> = Vec::new();
    let mut selected_line = 0usize;
    let hdr_pending = if app.lang == TuiLang::Ko {
        format!("확인할 스킬 ({})", ov.skills.pending_confirm.len())
    } else {
        format!("Waits for you ({})", ov.skills.pending_confirm.len())
    };
    lines.push(Line::from(Span::styled(
        hdr_pending,
        Style::default()
            .fg(Color::Yellow)
            .add_modifier(Modifier::BOLD),
    )));
    if ov.skills.pending_confirm.is_empty() {
        lines.push(Line::from(Span::styled(
            if app.lang == TuiLang::Ko {
                "  (없음)"
            } else {
                "  (none)"
            },
            Style::default().fg(Color::DarkGray),
        )));
    }
    for (idx, card) in ov.skills.pending_confirm.iter().enumerate() {
        let sel = idx == app.skill_cursor;
        if sel {
            selected_line = lines.len();
        }
        let sha_ok = card
            .inspection
            .on_disk_sha256
            .as_deref()
            .is_some_and(|d| d == card.record.content_sha256);
        let mut parts = vec![sanitize_tui_text(&card.record.name)];
        match card.eval.as_ref() {
            Some(ev) => {
                parts.push(match ev.passed {
                    true => app.lang.pick("Test passed", "시험 통과").to_string(),
                    false => app.lang.pick("Test failed", "시험 실패").to_string(),
                });
                let score = f64::from(ev.rubric_score_bps) / 100.0;
                parts.push(format!("{} {score}%", app.lang.pick("Score", "점수")));
            }
            None => parts.push(app.lang.pick("Not tested", "시험 전").to_string()),
        }
        if !sha_ok {
            parts.push(
                app.lang
                    .pick(
                        "The file on the disk is a different one",
                        "디스크의 파일이 다릅니다",
                    )
                    .to_string(),
            );
        }
        let row = format!("{} {}", if sel { "▸" } else { " " }, parts.join(" | "));
        lines.push(Line::from(Span::styled(
            truncate_width(&row, area.width.saturating_sub(4) as usize),
            if sel {
                Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else {
                Style::default()
            },
        )));
    }

    lines.push(Line::from(""));
    let hdr_q = if app.lang == TuiLang::Ko {
        format!("따로 빼 둔 스킬 ({})", ov.skills.quarantined.len())
    } else {
        format!("Set aside ({})", ov.skills.quarantined.len())
    };
    lines.push(Line::from(Span::styled(
        hdr_q,
        Style::default()
            .fg(Color::Magenta)
            .add_modifier(Modifier::BOLD),
    )));
    let base_idx = ov.skills.pending_confirm.len();
    if ov.skills.quarantined.is_empty() {
        lines.push(Line::from(Span::styled(
            if app.lang == TuiLang::Ko {
                "  (없음)"
            } else {
                "  (none)"
            },
            Style::default().fg(Color::DarkGray),
        )));
    }
    for (qi, card) in ov.skills.quarantined.iter().enumerate() {
        let sel = base_idx + qi == app.skill_cursor;
        if sel {
            selected_line = lines.len();
        }
        let row = format!(
            "{} {} | {}",
            if sel { "▸" } else { " " },
            sanitize_tui_text(&card.record.name),
            app.lang.pick(
                format!(
                    "set aside for {} of {} days",
                    card.quarantine_grace_days_elapsed, card.quarantine_grace_min_days
                ),
                format!(
                    "{}일째 ({}일 동안 보관)",
                    card.quarantine_grace_days_elapsed, card.quarantine_grace_min_days
                ),
            )
        );
        lines.push(Line::from(Span::styled(
            truncate_width(&row, area.width.saturating_sub(4) as usize),
            if sel {
                Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else {
                Style::default()
            },
        )));
    }

    if !app.bot_skills_v2.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            if app.lang == TuiLang::Ko {
                format!("설치된 스킬 v2 ({})", app.bot_skills_v2.len())
            } else {
                format!("Installed v2 skills ({})", app.bot_skills_v2.len())
            },
            Style::default().add_modifier(Modifier::BOLD),
        )));
        let max_w = area.width.saturating_sub(4) as usize;
        for sk in &app.bot_skills_v2 {
            let st = if sk.enabled {
                app.lang.pick("on", "켜짐")
            } else {
                app.lang.pick("off", "꺼짐")
            };
            let row = format!(
                "  {} [{}] {} ({})",
                sanitize_tui_text(&sk.slug),
                st,
                sanitize_tui_text(&sk.source_kind),
                sanitize_tui_text(&sk.lint_status)
            );
            lines.push(Line::from(truncate_width(&row, max_w)));
        }
    }

    if !app.plugins_v2.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            if app.lang == TuiLang::Ko {
                format!("플러그인 ({})", app.plugins_v2.len())
            } else {
                format!("Plugins ({})", app.plugins_v2.len())
            },
            Style::default().add_modifier(Modifier::BOLD),
        )));
        let max_w = area.width.saturating_sub(4) as usize;
        for plg in &app.plugins_v2 {
            let row = format!(
                "  {} v{} [{}] {}",
                sanitize_tui_text(&plg.slug),
                sanitize_tui_text(&plg.version),
                sanitize_tui_text(&plg.state),
                if plg.enabled { "on" } else { "off" }
            );
            lines.push(Line::from(truncate_width(&row, max_w)));
        }
    }

    let scroll_y = scroll_offset_for_row(selected_line, area.height.saturating_sub(2), lines.len());
    frame.render_widget(
        Paragraph::new(lines).scroll((scroll_y, 0)).block(block),
        area,
    );
}

fn draw_ontology_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = if app.lang == TuiLang::Ko {
        " 기억 — [r] 이 상태로 되돌리기 · [y] 예 · [n/Esc] 아니요 "
    } else {
        " Memory — [r] Go back to this · [y] Yes · [n/Esc] No "
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(truncate_width(title, area.width.saturating_sub(2) as usize));

    let Some(ov) = app.evolve_overview.as_ref() else {
        frame.render_widget(
            Paragraph::new(app.lang.pick("Loading...", "불러오는 중...")).block(block),
            area,
        );
        return;
    };
    let d = &ov.ontology.drift;
    let st = &ov.ontology.kg_storage;
    let mut lines = vec![
        Line::from(Span::styled(
            app.lang.pick(
                format!(
                    "Types {} ({} more suggested) · Predicates {} · Entities {} · Edges {}",
                    d.active_types, d.candidate_types, d.active_predicates, d.entities, d.relations
                ),
                format!(
                    "타입 {} (제안 {}개) · 술어 {} · 엔티티 {} · 엣지 {}",
                    d.active_types, d.candidate_types, d.active_predicates, d.entities, d.relations
                ),
            ),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(app.lang.pick(
            format!(
                "Drift {:.3} (Limit {:.2}) · Size of the memory {:.1}% · Problems {}",
                d.drift_score,
                d.drift_threshold,
                st.usage_percent,
                d.violations.len()
            ),
            format!(
                "변화 정도 {:.3} (한도 {:.2}) · 기억의 크기 {:.1}% · 문제 {}",
                d.drift_score,
                d.drift_threshold,
                st.usage_percent,
                d.violations.len()
            ),
        )),
    ];
    if d.drift_halted {
        lines.push(Line::from(Span::styled(
            app.lang.pick(
                "The memory has changed too much: new kinds of notes wait for you.",
                "기억이 너무 많이 바뀌어 새 항목을 자동으로 승인하지 않습니다.",
            ),
            Style::default().fg(Color::Red),
        )));
    }
    if let Some(ver) = app.pending_rollback_version {
        let banner = if app.lang == TuiLang::Ko {
            format!("⚠ 기억을 v{ver} 상태로 되돌릴까요? [y] 예 · [n]/Esc 아니요")
        } else {
            format!("⚠ Take the memory back to v{ver}? [y] yes · [n]/Esc no")
        };
        lines.push(Line::from(Span::styled(
            banner,
            Style::default()
                .fg(Color::Black)
                .bg(Color::Yellow)
                .add_modifier(Modifier::BOLD),
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        if app.lang == TuiLang::Ko {
            format!("저장된 상태 ({})", d.snapshots.len())
        } else {
            format!("Saved states ({})", d.snapshots.len())
        },
        Style::default().add_modifier(Modifier::BOLD),
    )));
    if d.snapshots.is_empty() {
        lines.push(Line::from(Span::styled(
            if app.lang == TuiLang::Ko {
                "  저장된 상태가 아직 없습니다."
            } else {
                "  No saved states yet."
            },
            Style::default().fg(Color::DarkGray),
        )));
    }
    let mut selected_line = 0usize;
    for (idx, snap) in d.snapshots.iter().enumerate() {
        let sel = idx == app.ontology_cursor;
        if sel {
            selected_line = lines.len();
        }
        let row = format!(
            "{} v{} | {} | {} {:.3}",
            if sel { "▸" } else { " " },
            snap.version,
            sanitize_tui_text(&snap.label),
            app.lang.pick("Drift", "변화 정도"),
            snap.drift_score
        );
        lines.push(Line::from(Span::styled(
            truncate_width(&row, area.width.saturating_sub(4) as usize),
            if sel {
                Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else {
                Style::default()
            },
        )));
    }

    if !app.bot_skills_v2.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            if app.lang == TuiLang::Ko {
                format!("설치된 스킬 v2 ({})", app.bot_skills_v2.len())
            } else {
                format!("Installed v2 skills ({})", app.bot_skills_v2.len())
            },
            Style::default().add_modifier(Modifier::BOLD),
        )));
        let max_w = area.width.saturating_sub(4) as usize;
        for sk in &app.bot_skills_v2 {
            let st = if sk.enabled {
                app.lang.pick("on", "켜짐")
            } else {
                app.lang.pick("off", "꺼짐")
            };
            let row = format!(
                "  {} [{}] {} ({})",
                sanitize_tui_text(&sk.slug),
                st,
                sanitize_tui_text(&sk.source_kind),
                sanitize_tui_text(&sk.lint_status)
            );
            lines.push(Line::from(truncate_width(&row, max_w)));
        }
    }

    let scroll_y = scroll_offset_for_row(selected_line, area.height.saturating_sub(2), lines.len());
    frame.render_widget(
        Paragraph::new(lines).scroll((scroll_y, 0)).block(block),
        area,
    );
}

/// So wide is the column that says whether an AI can be used.
const AI_STATE_COLUMNS: usize = 19;

fn draw_agents_jev_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(area);

    let top_title = if app.lang == TuiLang::Ko {
        " AI 계정 — [↑↓] 이동 · [Enter/l] 로그인·전환 · [c] 설정 · [t] 시험 · [r] 갱신 · [s] 동기화 "
    } else {
        " AI accounts — [↑↓] Move · [Enter/l] Sign in/Switch · [c] Config · [t] Test · [r] Refresh · [s] Sync "
    };
    let top_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(truncate_width(
            top_title,
            chunks[0].width.saturating_sub(2) as usize,
        ));

    let mut top_lines: Vec<Line<'_>> = Vec::new();
    let mut selected_agent_line = 0usize;
    if let Some(snap) = app.agents_snapshot.as_ref() {
        let max_w = chunks[0].width.saturating_sub(4) as usize;
        for (idx, ag) in snap.agents.iter().enumerate() {
            let sel = idx == app.agent_cursor;
            if sel {
                selected_agent_line = top_lines.len();
            }
            let avail = ag.models.iter().filter(|m| m.available).count();
            let active_acct = ag
                .managed_accounts
                .iter()
                .find(|m| m.active)
                .map(|m| m.label.as_str())
                .or(ag.active_managed_account.as_deref())
                .unwrap_or(app.lang.pick("System default", "시스템 기본"));
            let cursor_acct = if sel {
                ag.managed_accounts
                    .get(app.account_cursor)
                    .map(|m| format!("[< {} >]", sanitize_tui_text(&m.label)))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let line = format!(
                "{} [OAuth] {:<8} {} {} {} {cursor_acct}",
                if sel { "▸" } else { " " },
                ag.agent.as_str(),
                pad_width(
                    agent_word(ag.logged_in, ag.installed, app.lang),
                    AI_STATE_COLUMNS
                ),
                pad_width(&truncate_width(&sanitize_tui_text(active_acct), 14), 14),
                app.lang
                    .pick(format!("{avail} models"), format!("모델 {avail}개")),
            );
            top_lines.push(Line::from(Span::styled(
                truncate_width(&line, max_w),
                if sel {
                    Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
                } else if ag.logged_in {
                    Style::default().fg(Color::Green)
                } else {
                    Style::default().fg(Color::DarkGray)
                },
            )));
        }
        if !app.api_providers.is_empty() {
            let oauth_len = snap.agents.len();
            top_lines.push(Line::from(Span::styled(
                truncate_width(
                    if app.lang == TuiLang::Ko {
                        "── 키 또는 주소로 쓰는 AI (/login · [c] 설정 · [t] 시험) ──"
                    } else {
                        "── AIs with a key or an address (/login · [c] Config · [t] Test) ──"
                    },
                    max_w,
                ),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )));
            for (api_idx, ap) in app.api_providers.iter().enumerate() {
                let row_idx = oauth_len + api_idx;
                let sel = row_idx == app.agent_cursor;
                if sel {
                    selected_agent_line = top_lines.len();
                }
                let kind_tag = if ap.kind == "local" {
                    "[Local]"
                } else {
                    "[API]"
                };
                let line = format!(
                    "{} {:<7} {:<10} {} {:<10} {}",
                    if sel { "▸" } else { " " },
                    kind_tag,
                    ap.provider,
                    pad_width(
                        provider_word(ap.available, ap.configured, ap.kind == "local", app.lang),
                        AI_STATE_COLUMNS
                    ),
                    truncate_width(&sanitize_tui_text(&ap.auth_source), 10),
                    truncate_width(&sanitize_tui_text(&ap.default_model), 28)
                );
                top_lines.push(Line::from(Span::styled(
                    truncate_width(&line, max_w),
                    if sel {
                        Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
                    } else if ap.available {
                        Style::default().fg(Color::Green)
                    } else if ap.configured {
                        Style::default().fg(Color::Yellow)
                    } else {
                        Style::default().fg(Color::DarkGray)
                    },
                )));
            }
        }
        if let Some(sel_ag) = snap.agents.get(app.agent_cursor) {
            let add_hint = if sel_ag.agent == jeo_bot_types::CliAgentKind::Jeo {
                "Add: jbs account add --agent jeo --provider anthropic --label work".to_string()
            } else {
                format!(
                    "Add: jbs account add --agent {} --label work",
                    sel_ag.agent.as_str()
                )
            };
            top_lines.push(Line::from(Span::styled(
                truncate_width(&add_hint, max_w),
                Style::default().fg(Color::Cyan),
            )));
        } else if let Some(sel_ap) = app
            .agent_cursor
            .checked_sub(snap.agents.len())
            .and_then(|idx| app.api_providers.get(idx))
        {
            let set_hint = if sel_ap.provider == "ollama" {
                "Config: [c] or /login ollama | jbs provider set ollama --base-url http://127.0.0.1:11434".to_string()
            } else if matches!(sel_ap.provider.as_str(), "llama-cpp" | "vllm") {
                format!(
                    "Config: [c] or /login {} | [t] test | jbs provider set {} --base-url {}",
                    sel_ap.provider, sel_ap.provider, sel_ap.default_base_url
                )
            } else {
                format!(
                    "Config: [c] or /login {} | [t] test | jbs provider set {} --api-key-stdin",
                    sel_ap.provider, sel_ap.provider
                )
            };
            top_lines.push(Line::from(Span::styled(
                truncate_width(&set_hint, max_w),
                Style::default().fg(Color::Cyan),
            )));
            if app.agent_cursor + 1 == snap.agents.len() + app.api_providers.len() {
                selected_agent_line = top_lines.len().saturating_sub(1);
            }
        }
    } else {
        top_lines.push(Line::from(
            app.lang
                .pick("Loading... ([r] Refresh)", "불러오는 중... ([r] 갱신)"),
        ));
    }
    let agents_scroll_y = scroll_offset_for_row(
        selected_agent_line,
        chunks[0].height.saturating_sub(2),
        top_lines.len(),
    );
    frame.render_widget(
        Paragraph::new(top_lines)
            .scroll((agents_scroll_y, 0))
            .block(top_block),
        chunks[0],
    );

    let bot_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(
            app.lang
                .pick(" JEV · RTK · Receipts ", " JEV · RTK · 영수증 "),
        );

    let mut bot_lines: Vec<Line<'_>> = Vec::new();
    if let Some(ov) = app.evolve_overview.as_ref() {
        let j = &ov.jev;
        let max_w = chunks[1].width.saturating_sub(4) as usize;
        let mode = sanitize_tui_text(&j.mode);
        let mode = jev_mode_word(&mode, app.lang);
        let (connections, receipts) = (j.breakers.len(), j.receipt_entries.len());
        bot_lines.push(Line::from(app.lang.pick(
            format!("JEV: Mode {mode} · Connections {connections} · Receipts {receipts}"),
            format!("JEV: 모드 {mode} · 연결 {connections} · 영수증 {receipts}"),
        )));
        let (tokens, percent, runs) = (
            j.rtk.estimated_tokens_saved,
            j.rtk.savings_percent,
            j.rtk.total_runs,
        );
        bot_lines.push(Line::from(app.lang.pick(
            format!("Saved by RTK: about {tokens} tokens, {percent}% in {runs} runs"),
            format!("RTK로 줄인 양: 약 {tokens} 토큰, {runs}번 실행에서 {percent}%"),
        )));
        for dec in j.recent_decisions.iter().rev().take(3) {
            let txt = format!(
                "  {} {} -> {} ({}ms)",
                app.lang.pick("Answer:", "답:"),
                sanitize_tui_text(&dec.op),
                sanitize_tui_text(&dec.verdict),
                dec.latency_ms
            );
            bot_lines.push(Line::from(Span::styled(
                truncate_width(&txt, max_w),
                Style::default().fg(Color::Gray),
            )));
        }
        for rc in j.receipt_entries.iter().take(2) {
            let hash = rc
                .get("receipt_sha256")
                .or_else(|| rc.get("hash"))
                .and_then(|v| v.as_str())
                .unwrap_or("-");
            bot_lines.push(Line::from(Span::styled(
                truncate_width(
                    &format!(
                        "  {} {}",
                        app.lang.pick("Receipt:", "영수증:"),
                        sanitize_tui_text(hash)
                    ),
                    max_w,
                ),
                Style::default().fg(Color::DarkGray),
            )));
        }
    } else {
        bot_lines.push(Line::from(app.lang.pick("Loading...", "불러오는 중...")));
    }
    frame.render_widget(Paragraph::new(bot_lines).block(bot_block), chunks[1]);
}

fn draw_cua_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = if app.lang == TuiLang::Ko {
        " 화면 조작 — [r] 새로고침 · [↑↓] 스크롤 "
    } else {
        " Screen control — [r] Refresh · [↑↓] Scroll "
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(truncate_width(title, area.width.saturating_sub(2) as usize));

    let Some(ov) = app.evolve_overview.as_ref() else {
        frame.render_widget(
            Paragraph::new(app.lang.pick("Loading...", "불러오는 중...")).block(block),
            area,
        );
        return;
    };
    let c = &ov.cua;
    let drv_txt = if c.driver_available {
        format!(
            "{} ({})",
            if c.driver_name.is_empty() {
                "BrowserCdpDriver"
            } else {
                c.driver_name.as_str()
            },
            c.driver_binary.as_deref().unwrap_or("detected")
        )
    } else {
        app.lang
            .pick(
                "BrowserCdpDriver (no browser binary)",
                "BrowserCdpDriver (브라우저 없음)",
            )
            .to_string()
    };
    let state_txt = if c.enabled {
        app.lang
            .pick(format!("ON · {drv_txt}"), format!("켜짐 · {drv_txt}"))
    } else {
        app.lang
            .pick(format!("OFF · {drv_txt}"), format!("꺼짐 · {drv_txt}"))
    };
    let cov = c
        .receipt_coverage_pct
        .map(|p| format!("{p}%"))
        .unwrap_or_else(|| "—".to_string());
    let (allowed, refused, asked) = (c.allowed_count, c.denied_count, c.needs_confirm_count);
    let max_w = area.width.saturating_sub(4) as usize;
    let mut lines = vec![
        Line::from(Span::styled(
            truncate_width(&state_txt, max_w),
            Style::default()
                .fg(if c.enabled {
                    Color::Green
                } else {
                    Color::Yellow
                })
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(app.lang.pick(
            format!(
                "Limits: {} actions a minute, {} steps, {} repeats",
                c.max_actions_per_min, c.max_steps, c.max_repeats
            ),
            format!(
                "한도: 1분에 {}번, 최대 {}단계, 반복 {}번",
                c.max_actions_per_min, c.max_steps, c.max_repeats
            ),
        )),
        Line::from(app.lang.pick(
            format!("Allowed {allowed} · Refused {refused} · Asked you first {asked} · With a receipt {cov}"),
            format!("허용 {allowed} · 거절 {refused} · 먼저 물어봄 {asked} · 영수증이 있는 요청 {cov}"),
        )),
        Line::from(app.lang.pick(
            format!(
                "Sandbox: {}",
                if app.sandbox_summary.is_empty() {
                    "observe"
                } else {
                    app.sandbox_summary.as_str()
                }
            ),
            format!(
                "샌드박스: {}",
                if app.sandbox_summary.is_empty() {
                    "observe"
                } else {
                    app.sandbox_summary.as_str()
                }
            ),
        )),
        Line::from(""),
        Line::from(Span::styled(
            app.lang.pick("Refused lately, and receipts", "최근 거절과 영수증"),
            Style::default().add_modifier(Modifier::BOLD),
        )),
    ];
    for entry in c.recent_denials.iter().take(6) {
        let s = serde_json::to_string(entry).unwrap_or_default();
        lines.push(Line::from(Span::styled(
            truncate_width(
                &format!(
                    "  {} {}",
                    app.lang.pick("Refused", "거절"),
                    sanitize_tui_text(&s)
                ),
                max_w,
            ),
            Style::default().fg(Color::Red),
        )));
    }
    for entry in c.recent_receipts.iter().take(6) {
        let s = serde_json::to_string(entry).unwrap_or_default();
        lines.push(Line::from(Span::styled(
            truncate_width(
                &format!(
                    "  {} {}",
                    app.lang.pick("Receipt", "영수증"),
                    sanitize_tui_text(&s)
                ),
                max_w,
            ),
            Style::default().fg(Color::Green),
        )));
    }
    if c.recent_denials.is_empty() && c.recent_receipts.is_empty() {
        lines.push(Line::from(Span::styled(
            app.lang
                .pick("  Nothing was refused.", "  거절된 작업이 없습니다."),
            Style::default().fg(Color::DarkGray),
        )));
    }
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .scroll((app.cua_scroll, 0))
            .block(block),
        area,
    );
}

fn draw_slash_palette(
    frame: &mut Frame<'_>,
    area: Rect,
    matches: &[&super::state::SlashCommandSpec],
) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
        .title(" Commands (Tab completes) ");

    let lines: Vec<Line<'_>> = matches
        .iter()
        .take(MAX_PALETTE_ROWS)
        .map(|spec| {
            let mut spans = vec![Span::styled(
                spec.name,
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            )];
            if !spec.args.is_empty() {
                spans.push(Span::raw(" "));
                spans.push(Span::styled(spec.args, Style::default().fg(Color::Yellow)));
            }
            spans.push(Span::styled(" — ", Style::default().fg(Color::DarkGray)));
            spans.push(Span::raw(spec.summary));
            Line::from(spans)
        })
        .collect();

    let palette = Paragraph::new(lines).block(block);
    frame.render_widget(palette, area);
}

fn draw_input(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let focused = app.focus == FocusPane::Input && app.modal == ActiveModal::None;
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(focused))
        .title_bottom(Line::from(Span::styled(
            app.lang.pick(
                " Alt+1..6/F1..F6 Pages · Ctrl+B Bot · Ctrl+M AI · Tab Focus · / Commands ",
                " Alt+1..6/F1..F6 화면 · Ctrl+B 봇 · Ctrl+M AI · Tab 이동 · / 명령 ",
            ),
            Style::default().fg(Color::DarkGray),
        )));

    let inner = block.inner(area);
    let prompt = "> ";
    let prompt_w = 2usize;
    let avail_w = (inner.width as usize).saturating_sub(prompt_w);

    let before = app.input_before_cursor();
    let cursor_col = Span::raw(before).width();
    let scroll_cols = if avail_w > 0 && cursor_col >= avail_w {
        cursor_col - avail_w + 1
    } else {
        0
    };
    let visible_input = slice_by_display_cols(&app.input, scroll_cols, avail_w);

    let line = Line::from(vec![
        Span::styled(
            prompt,
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(visible_input),
    ]);

    frame.render_widget(Paragraph::new(line).block(block), area);

    if focused && inner.width > 0 && inner.height > 0 {
        let rel_x = prompt_w.saturating_add(cursor_col.saturating_sub(scroll_cols)) as u16;
        let max_x = inner.x.saturating_add(inner.width.saturating_sub(1));
        let cursor_x = inner.x.saturating_add(rel_x).min(max_x);
        frame.set_cursor_position(Position::new(cursor_x, inner.y));
    }
}

fn draw_model_picker(
    frame: &mut Frame<'_>,
    area: Rect,
    app: &TuiApp,
    items: &[super::state::ModelPickerItem],
    selected: usize,
) {
    let height = (items.len() as u16).saturating_add(4).clamp(6, 18);
    let popup = centered_rect(72, height, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
        .title(" Select Model / Profile (Ctrl+M) ")
        .title_bottom(" Up/Down · Enter Select · Esc Cancel ");

    let inner_w = popup.width.saturating_sub(4) as usize;
    let rows: Vec<ListItem<'_>> = items
        .iter()
        .map(|item| {
            let active = if item.mode == app.mode { " *" } else { "" };
            let label_full = format!("{}{active}", item.label);
            let label_budget = inner_w.saturating_mul(2) / 3;
            let label_str = truncate_width(&label_full, label_budget.max(12));
            let detail_budget = inner_w.saturating_sub(Span::raw(&label_str).width() + 2);
            let detail_str = truncate_width(&item.detail, detail_budget);
            ListItem::new(Line::from(vec![
                Span::styled(label_str, Style::default().add_modifier(Modifier::BOLD)),
                Span::styled("  ", Style::default()),
                Span::styled(detail_str, Style::default().fg(Color::DarkGray)),
            ]))
        })
        .collect();

    let list = List::new(rows)
        .block(block)
        .highlight_symbol("▸ ")
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD));

    let mut state = ListState::default();
    if !items.is_empty() {
        state.select(Some(selected.min(items.len() - 1)));
    }
    frame.render_stateful_widget(list, popup, &mut state);
}

fn draw_thinking_picker(frame: &mut Frame<'_>, area: Rect, app: &TuiApp, selected: usize) {
    let height = (ThinkingLevel::ALL.len() as u16).saturating_add(4);
    let popup = centered_rect(60, height, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Magenta))
        .title(" Select Thinking Level (Ctrl+T) ")
        .title_bottom(" Up/Down · Enter Select · Esc Cancel ");

    let rows: Vec<ListItem<'_>> = ThinkingLevel::ALL
        .iter()
        .copied()
        .map(|lvl| {
            let active = if lvl == app.thinking { " *" } else { "" };
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("{:<7}{active}", lvl.as_str()),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    thinking_level_detail(lvl),
                    Style::default().fg(Color::DarkGray),
                ),
            ]))
        })
        .collect();

    let list = List::new(rows)
        .block(block)
        .highlight_symbol("▸ ")
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD));

    let mut state = ListState::default();
    state.select(Some(selected.min(ThinkingLevel::ALL.len() - 1)));
    frame.render_stateful_widget(list, popup, &mut state);
}

fn draw_login_menu(frame: &mut Frame<'_>, area: Rect, items: &[LoginMenuItem], selected: usize) {
    let height = (items.len() as u16)
        .saturating_add(4)
        .clamp(8, area.height.saturating_sub(2));
    let popup = centered_rect(82, height, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Cyan))
        .title(" /login — Select OAuth Agent or API/Local Provider ")
        .title_bottom(" ↑/↓ Move · Enter Login/Config · Esc Cancel ");

    let inner_w = popup.width.saturating_sub(4) as usize;
    let rows: Vec<ListItem<'_>> = items
        .iter()
        .map(|item| {
            let st_color = match item.status_text.as_str() {
                "ON" => Color::Green,
                "CFG" => Color::Yellow,
                _ => Color::DarkGray,
            };
            let prefix = format!("{:<7} {:<11} ", item.badge, item.id);
            let status = format!("{:<3} ", item.status_text);
            let used = Span::raw(&prefix).width() + Span::raw(&status).width();
            let detail_budget = inner_w.saturating_sub(used);
            let detail_str = truncate_width(&sanitize_tui_text(&item.detail), detail_budget);
            ListItem::new(Line::from(vec![
                Span::styled(prefix, Style::default().add_modifier(Modifier::BOLD)),
                Span::styled(status, Style::default().fg(st_color)),
                Span::styled(detail_str, Style::default().fg(Color::Gray)),
            ]))
        })
        .collect();

    let list = List::new(rows)
        .block(block)
        .highlight_symbol("▸ ")
        .highlight_style(Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD));

    let mut state = ListState::default();
    if !items.is_empty() {
        state.select(Some(selected.min(items.len() - 1)));
    }
    frame.render_stateful_widget(list, popup, &mut state);
}

fn draw_provider_config_modal(frame: &mut Frame<'_>, area: Rect, cfg: &ProviderConfigModal) {
    let fields = cfg.fields();
    let err_rows = u16::from(cfg.error_msg.is_some());
    let height = (fields.len() as u16 + 4 + err_rows).clamp(9, area.height.saturating_sub(2));
    let popup = centered_rect(86, height, area);
    frame.render_widget(Clear, popup);

    let title = format!(" Configure {} ({}) ", cfg.display_name, cfg.provider);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Yellow))
        .title(truncate_width(
            &title,
            popup.width.saturating_sub(2) as usize,
        ))
        .title_bottom(" Tab/↑↓ Field · ←→ Option · Ctrl+S Save · Esc Cancel ");

    let inner_w = popup.width.saturating_sub(4) as usize;
    let cur_idx = cfg.focused_field.min(fields.len().saturating_sub(1));
    let mut lines: Vec<Line<'_>> = Vec::with_capacity(fields.len() + 2);

    for (idx, field) in fields.iter().copied().enumerate() {
        let active = idx == cur_idx;
        let marker = if active { "▸ " } else { "  " };
        let line = match field {
            ProviderConfigField::AuthSource => {
                let allowed = cfg.allowed_auth_sources();
                let mut spans = vec![Span::styled(
                    format!("{marker}Auth Source : "),
                    if active {
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                    },
                )];
                for src in allowed {
                    let sel = src == cfg.auth_source;
                    let label = if sel {
                        format!("[{}]", src.as_str())
                    } else {
                        format!(" {} ", src.as_str())
                    };
                    spans.push(Span::styled(
                        label,
                        if sel {
                            Style::default()
                                .fg(Color::Black)
                                .bg(Color::Cyan)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(Color::Gray)
                        },
                    ));
                    spans.push(Span::raw(" "));
                }
                Line::from(spans)
            }
            ProviderConfigField::ApiKey => {
                let masked = if !cfg.api_key_buf.is_empty() {
                    "*".repeat(cfg.api_key_buf.chars().count().min(32))
                } else if cfg.has_stored_key {
                    "(stored — blank keeps)".to_string()
                } else {
                    "(hidden — type key)".to_string()
                };
                let val_budget = inner_w.saturating_sub(16);
                let val = truncate_width(&masked, val_budget);
                Line::from(vec![
                    Span::styled(
                        format!("{marker}API Key     : "),
                        if active {
                            Style::default()
                                .fg(Color::Cyan)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                        },
                    ),
                    Span::styled(
                        val,
                        if cfg.api_key_buf.is_empty() {
                            Style::default().fg(Color::DarkGray)
                        } else {
                            Style::default().fg(Color::Yellow)
                        },
                    ),
                ])
            }
            ProviderConfigField::ApiKeyEnv => {
                let val_budget = inner_w.saturating_sub(16);
                let val = truncate_width(&sanitize_tui_text(&cfg.api_key_env), val_budget);
                Line::from(vec![
                    Span::styled(
                        format!("{marker}API Key Env : "),
                        if active {
                            Style::default()
                                .fg(Color::Cyan)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                        },
                    ),
                    Span::raw(val),
                ])
            }
            ProviderConfigField::BaseUrl => {
                let display = if cfg.base_url.is_empty() {
                    format!("({})", cfg.default_base_url)
                } else {
                    sanitize_tui_text(&cfg.base_url)
                };
                let val_budget = inner_w.saturating_sub(16);
                let val = truncate_width(&display, val_budget);
                Line::from(vec![
                    Span::styled(
                        format!("{marker}Base URL    : "),
                        if active {
                            Style::default()
                                .fg(Color::Cyan)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                        },
                    ),
                    Span::styled(
                        val,
                        if cfg.base_url.is_empty() {
                            Style::default().fg(Color::DarkGray)
                        } else {
                            Style::default()
                        },
                    ),
                ])
            }
            ProviderConfigField::DefaultModel => {
                let val_budget = inner_w.saturating_sub(16);
                let val = truncate_width(&sanitize_tui_text(&cfg.default_model), val_budget);
                Line::from(vec![
                    Span::styled(
                        format!("{marker}Model       : "),
                        if active {
                            Style::default()
                                .fg(Color::Cyan)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                        },
                    ),
                    Span::raw(val),
                ])
            }
            ProviderConfigField::SyncRouter => Line::from(vec![
                Span::styled(
                    format!("{marker}Sync Router : "),
                    if active {
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                    },
                ),
                Span::styled(
                    if cfg.sync_router { "[x] yes" } else { "[ ] no" },
                    if cfg.sync_router {
                        Style::default().fg(Color::Green)
                    } else {
                        Style::default().fg(Color::Gray)
                    },
                ),
            ]),
            ProviderConfigField::Actions => {
                let labels = ["Save", "Test", "Remove", "Cancel"];
                let mut spans = vec![Span::styled(
                    marker,
                    if active {
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default()
                    },
                )];
                for (bi, lbl) in labels.iter().enumerate() {
                    let sel = active && cfg.action_cursor == bi;
                    spans.push(Span::styled(
                        format!(" [{lbl}] "),
                        if sel {
                            Style::default()
                                .fg(Color::Black)
                                .bg(if bi == 2 { Color::Red } else { Color::Cyan })
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default().fg(if bi == 2 { Color::Red } else { Color::Gray })
                        },
                    ));
                    spans.push(Span::raw(" "));
                }
                Line::from(spans)
            }
        };
        lines.push(line);
    }

    if let Some(ref err) = cfg.error_msg {
        lines.push(Line::from(Span::styled(
            truncate_width(&format!("! {}", sanitize_tui_text(err)), inner_w),
            Style::default().fg(Color::Red),
        )));
    }

    frame.render_widget(Paragraph::new(lines).block(block), popup);
}

fn centered_rect(percent_x: u16, height: u16, area: Rect) -> Rect {
    let width = ((u32::from(area.width) * u32::from(percent_x)) / 100) as u16;
    let popup_w = width.max(24).min(area.width);
    let popup_h = height.min(area.height);
    let x = area
        .x
        .saturating_add(area.width.saturating_sub(popup_w) / 2);
    let y = area
        .y
        .saturating_add(area.height.saturating_sub(popup_h) / 2);
    Rect::new(x, y, popup_w, popup_h)
}

/// `text` and as many spaces as it takes to fill the column: a Korean letter is two wide.
fn pad_width(text: &str, columns: usize) -> String {
    let rest = columns.saturating_sub(Span::raw(text).width());
    format!("{text}{}", " ".repeat(rest))
}

fn truncate_width(s: &str, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    let mut buf = [0u8; 4];
    let total_w = Span::raw(s).width();
    if total_w <= max_cols {
        return s.to_string();
    }
    if max_cols == 1 {
        return "…".to_string();
    }
    let budget = max_cols - 1;
    let mut used = 0usize;
    let mut out = String::new();
    for ch in s.chars() {
        let ch_str: &str = ch.encode_utf8(&mut buf);
        let w = Span::raw(ch_str).width();
        if used + w > budget {
            break;
        }
        used += w;
        out.push(ch);
    }
    out.push('…');
    out
}

/// Strip ANSI escape sequences (CSI/OSC/ESC) and unsafe C0/C1 control characters
/// from untrusted prompt/LLM/error strings before rendering into the terminal.
pub fn sanitize_terminal_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    // CSI sequence: consume until final byte in 0x40..=0x7E
                    let _ = chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    // OSC sequence: consume until BEL (\x07) or ST (\x1b\\)
                    let _ = chars.next();
                    while let Some(c) = chars.next() {
                        if c == '\x07' {
                            break;
                        }
                        if c == '\x1b' && chars.peek() == Some(&'\\') {
                            let _ = chars.next();
                            break;
                        }
                    }
                }
                Some(_) => {
                    let _ = chars.next();
                }
                None => {}
            }
            continue;
        }
        if ch == '\t' {
            out.push_str("  ");
            continue;
        }
        if ch == '\n' {
            out.push('\n');
            continue;
        }
        if ch == '\r' || ch.is_control() {
            continue;
        }
        out.push(ch);
    }
    out
}

fn slice_by_display_cols(s: &str, skip_cols: usize, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    let mut buf = [0u8; 4];
    let mut col = 0usize;
    let mut used = 0usize;
    let mut out = String::new();
    for ch in s.chars() {
        let ch_str: &str = ch.encode_utf8(&mut buf);
        let w = Span::raw(ch_str).width();
        if col < skip_cols {
            col += w;
            continue;
        }
        if used + w > max_cols {
            break;
        }
        used += w;
        out.push(ch);
    }
    out
}
