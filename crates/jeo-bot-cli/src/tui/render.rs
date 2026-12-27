use super::state::{
    matching_slash_commands, thinking_level_detail, ActiveModal, FocusPane, TuiApp,
};
use jeo_bot_types::{AgentRole, TaskEventRecord, TaskRecord, TaskState, ThinkingLevel};
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};
use ratatui::Frame;

const MAX_VISIBLE_EVENTS: usize = 5;
const MAX_PALETTE_ROWS: usize = 6;

pub fn draw(frame: &mut Frame<'_>, app: &TuiApp) {
    let area = frame.area();
    let show_palette = app.input.starts_with('/') && app.modal == ActiveModal::None;
    let slash_matches = if show_palette {
        matching_slash_commands(&app.input)
    } else {
        Vec::new()
    };

    let mut vertical_constraints = vec![Constraint::Length(3), Constraint::Min(6)];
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

    let middle = chunks[1];
    let left_width = compute_sidebar_width(middle.width);
    let panes = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Length(left_width), Constraint::Min(10)])
        .split(middle);

    draw_sidebar(frame, panes[0], app);
    draw_main(frame, panes[1], app);

    let input_area = if !slash_matches.is_empty() {
        draw_slash_palette(frame, chunks[2], &slash_matches);
        chunks[3]
    } else {
        chunks[2]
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

fn draw_header(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let mut spans = Vec::new();
    let inner_w = area.width.saturating_sub(2) as usize;
    let role_tag = if app.role == AgentRole::Coding {
        " [code]"
    } else {
        ""
    };
    if inner_w < 98 {
        let dry_tag = if app.dry_run { " [dry]" } else { "" };
        let counts_str = format!(
            "R:{} C:{} D:{}",
            app.counts.running, app.counts.needs_confirm, app.counts.done
        );
        let fixed_w = app.active_bot.len()
            + 1
            + dry_tag.len()
            + role_tag.len()
            + 3
            + 3
            + 6
            + app.thinking.as_str().len()
            + 3
            + counts_str.len();
        let mode_budget = inner_w.saturating_sub(fixed_w).max(6);
        let mode_str = truncate_width(&app.mode.to_string(), mode_budget);
        spans.push(Span::styled(
            format!("@{}", app.active_bot),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ));
        if app.dry_run {
            spans.push(Span::styled(
                dry_tag,
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if !role_tag.is_empty() {
            spans.push(Span::styled(
                role_tag,
                Style::default()
                    .fg(Color::Blue)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
        spans.push(Span::styled(mode_str, Style::default().fg(Color::Green)));
        spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
        spans.push(Span::styled(
            format!("think:{}", app.thinking),
            Style::default().fg(Color::Magenta),
        ));
        spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
        spans.push(Span::styled(
            counts_str,
            if app.counts.needs_confirm > 0 {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            },
        ));
    } else {
        spans.push(Span::styled(
            format!("@{}", app.active_bot),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ));
        if app.dry_run {
            spans.push(Span::raw(" "));
            spans.push(Span::styled(
                "[dry-run]",
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if !role_tag.is_empty() {
            spans.push(Span::styled(
                role_tag,
                Style::default()
                    .fg(Color::Blue)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
        spans.push(Span::styled(
            app.mode.to_string(),
            Style::default().fg(Color::Green),
        ));
        spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
        spans.push(Span::styled(
            format!("think:{}", app.thinking),
            Style::default().fg(Color::Magenta),
        ));
        spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
        spans.push(Span::styled(
            format!("RUN:{}", app.counts.running),
            Style::default().fg(Color::Cyan),
        ));
        spans.push(Span::raw(" · "));
        spans.push(Span::styled(
            format!("CONFIRM:{}", app.counts.needs_confirm),
            if app.counts.needs_confirm > 0 {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            },
        ));
        spans.push(Span::raw(" · "));
        spans.push(Span::styled(
            format!("DONE:{}", app.counts.done),
            Style::default().fg(Color::Green),
        ));
        if app.counts.failed > 0 {
            spans.push(Span::raw(" · "));
            spans.push(Span::styled(
                format!("FAIL:{}", app.counts.failed),
                Style::default().fg(Color::Red),
            ));
        }
        spans.push(Span::styled(" | ", Style::default().fg(Color::DarkGray)));
        let saved_str = match app.token_saved_pct {
            Some(pct) => format!("{pct}%"),
            None => "—".to_string(),
        };
        spans.push(Span::raw(format!(
            "mem:{}L/{}R · saved:{saved_str}",
            app.memory_core_lines, app.memory_recall_count
        )));
    }

    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .title_top(Line::from(vec![
            Span::styled(" jeo-bot ", Style::default().add_modifier(Modifier::BOLD)),
            Span::styled(
                format!("({}) ", app.thinking_source),
                Style::default().fg(Color::DarkGray),
            ),
        ]));

    if let Some(notice) = &app.notice {
        let max_notice = area.width.saturating_sub(4) as usize;
        let clipped = truncate_width(&sanitize_terminal_text(notice), max_notice);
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
        .title(format!(" Tasks & Inbox ({}) ", app.tasks.len()));

    if app.tasks.is_empty() {
        let empty = Paragraph::new("No tasks yet.\nSubmit a prompt below.")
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
        .map(|task| render_task_row(task, spinner, inner_width))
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

fn render_task_row(task: &TaskRecord, spinner: char, inner_width: usize) -> ListItem<'static> {
    let id_text = format!("#{} ", task.id);
    let spin_text = if task.state == TaskState::Running {
        format!("{spinner} ")
    } else {
        String::new()
    };
    let pill_text = task.state.short_pill();
    let prefix_width = Span::raw(&id_text).width()
        + Span::raw(&spin_text).width()
        + Span::raw(pill_text).width()
        + 1;
    let title_budget = inner_width.saturating_sub(prefix_width);
    let title = truncate_width(&sanitize_terminal_text(&task.title), title_budget);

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
    let clipped_route = truncate_width(&sanitize_terminal_text(&route_label), route_budget);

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
            .title(" Main ");
        let welcome = Paragraph::new(
            "Type a prompt below and press Enter to submit.\n\
             Press Ctrl+M for Model/Profile, Ctrl+T for Thinking, or / for commands.",
        )
        .wrap(Wrap { trim: false })
        .style(Style::default().fg(Color::DarkGray))
        .block(block);
        frame.render_widget(welcome, area);
        return;
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(focused))
        .title(format!(" Task #{} · {} ", task.id, task.state.short_pill()));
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
    let confirm_h = if task.state == TaskState::NeedsConfirm {
        let raw = (task.confirm_options.len() as u16).saturating_add(4);
        raw.max(5).min((inner.height / 2).saturating_add(2))
    } else {
        0
    };
    let events_h = if events.is_empty() || inner.height < 10 {
        0
    } else {
        (events.len().min(MAX_VISIBLE_EVENTS) as u16).saturating_add(2)
    };

    let mut constraints = vec![Constraint::Length(header_h)];
    if confirm_h > 0 {
        constraints.push(Constraint::Length(confirm_h));
    }
    constraints.push(Constraint::Min(1));
    if events_h > 0 {
        constraints.push(Constraint::Length(events_h));
    }

    let sections = Layout::default()
        .direction(Direction::Vertical)
        .constraints(constraints)
        .split(inner);

    let mut idx = 0;
    draw_answer_header(frame, sections[idx], task);
    idx += 1;

    if confirm_h > 0 {
        draw_confirm_card(frame, sections[idx], task, app.confirm_cursor);
        idx += 1;
    }

    draw_task_body(
        frame,
        sections[idx],
        task,
        app.body_scroll,
        app.spinner_char(),
    );
    idx += 1;

    if events_h > 0 {
        draw_event_log(frame, sections[idx], events);
    }
}

fn draw_answer_header(frame: &mut Frame<'_>, area: Rect, task: &TaskRecord) {
    let provider = task.provider.as_deref().unwrap_or("-");
    let model = task.model.as_deref().unwrap_or("-");
    let eff_think = task.effective_thinking.unwrap_or(task.requested_thinking);
    let latency = task
        .latency_ms
        .map_or_else(|| "-".to_string(), |ms| format!("{ms}ms"));

    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!("#{} ", task.id),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                sanitize_terminal_text(&task.title),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            sanitize_terminal_text(&format!(
                "{} | {provider}/{model} | think:{eff_think} | {latency} | fallbacks:{}",
                task.mode, task.fallback_count
            )),
            Style::default().fg(Color::DarkGray),
        )),
    ];

    if let Some(note) = &task.thinking_note {
        lines.push(Line::from(Span::styled(
            format!("note: {}", sanitize_terminal_text(note)),
            Style::default().fg(Color::Yellow),
        )));
    }

    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_confirm_card(frame: &mut Frame<'_>, area: Rect, task: &TaskRecord, confirm_cursor: usize) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::Yellow))
        .title(format!(" Needs Confirm — Task #{} ", task.id));

    let question = task
        .confirm_question
        .as_deref()
        .unwrap_or("Confirm next action:");

    let mut lines = vec![Line::from(Span::styled(
        sanitize_terminal_text(question),
        Style::default().add_modifier(Modifier::BOLD),
    ))];

    for (idx, option) in task.confirm_options.iter().enumerate() {
        let selected = idx == confirm_cursor;
        let prefix = if selected { "> " } else { "  " };
        let style = if selected {
            Style::default()
                .fg(Color::Yellow)
                .add_modifier(Modifier::BOLD | Modifier::REVERSED)
        } else {
            Style::default()
        };
        lines.push(Line::from(Span::styled(
            format!("{prefix}{}. {}", idx + 1, sanitize_terminal_text(option)),
            style,
        )));
    }

    lines.push(Line::from(Span::styled(
        format!("Up/Down + Enter or /confirm {} <n>", task.id),
        Style::default().fg(Color::DarkGray),
    )));

    let card = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(block);
    frame.render_widget(card, area);
}

fn draw_task_body(
    frame: &mut Frame<'_>,
    area: Rect,
    task: &TaskRecord,
    body_scroll: u16,
    spinner: char,
) {
    let mut lines = vec![Line::from(Span::styled(
        "Prompt:",
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    ))];
    for line in sanitize_terminal_text(&task.prompt).lines() {
        lines.push(Line::from(line.to_string()));
    }
    if task.prompt.is_empty() {
        lines.push(Line::from(Span::styled(
            "(empty)",
            Style::default().fg(Color::DarkGray),
        )));
    }

    lines.push(Line::from(""));

    if let Some(resp) = &task.result_text {
        lines.push(Line::from(Span::styled(
            "Response:",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )));
        for line in sanitize_terminal_text(resp).lines() {
            lines.push(Line::from(line.to_string()));
        }
    } else if let Some(err) = &task.error_text {
        lines.push(Line::from(Span::styled(
            "Error:",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));
        for line in sanitize_terminal_text(err).lines() {
            lines.push(Line::from(line.to_string()));
        }
    } else if task.state == TaskState::Running {
        let stage = if task.stage.is_empty() {
            "running"
        } else {
            &task.stage
        };
        lines.push(Line::from(Span::styled(
            format!("{spinner} Stage: {stage}"),
            Style::default().fg(Color::Cyan),
        )));
    } else if task.state == TaskState::Queued {
        lines.push(Line::from(Span::styled(
            "Queued — waiting for worker...",
            Style::default().fg(Color::DarkGray),
        )));
    } else if task.state == TaskState::Cancelled {
        lines.push(Line::from(Span::styled(
            "Task cancelled.",
            Style::default().fg(Color::DarkGray),
        )));
    }

    let body = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .scroll((body_scroll, 0));
    frame.render_widget(body, area);
}

fn draw_event_log(frame: &mut Frame<'_>, area: Rect, events: &[TaskEventRecord]) {
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(" Events ");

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
            Line::from(vec![
                Span::styled(
                    format!("[{}] ", sanitize_terminal_text(label)),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(sanitize_terminal_text(&ev.message), msg_style),
            ])
        })
        .collect();

    let log = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(block);
    frame.render_widget(log, area);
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
        .title(" Slash Commands (Tab autocomplete) ");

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
            " Ctrl+M Mode · Ctrl+T Think · Tab Focus · / Cmds · Esc Back ",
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
