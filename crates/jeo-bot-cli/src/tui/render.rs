use super::state::{
    matching_slash_commands, thinking_level_detail, ActiveModal, FocusPane, TaskFilter, TuiApp,
    TuiLang, TuiView,
};
use jeo_bot_policy::{redact_secrets, strip_ansi_bidi_and_controls};
use jeo_bot_types::{
    redact_workspace_display, sanitize_agent_text, AgentRole, TaskEventRecord, TaskRecord,
    TaskState, ThinkingLevel,
};
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};
use ratatui::Frame;

const MAX_VISIBLE_EVENTS: usize = 5;
const MAX_PALETTE_ROWS: usize = 6;

pub fn sanitize_tui_text(s: &str) -> String {
    let stripped = strip_ansi_bidi_and_controls(s);
    let redacted = redact_secrets(&stripped).text;
    let masked = sanitize_agent_text(&redacted);
    sanitize_terminal_text(&masked)
}

pub fn draw(frame: &mut Frame<'_>, app: &TuiApp) {
    let area = frame.area();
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
        TuiView::Items => draw_items_view(frame, middle, app),
        TuiView::Orch => draw_orch_view(frame, middle, app),
        TuiView::Automations => draw_automations_view(frame, middle, app),
        TuiView::Sessions => draw_sessions_view(frame, middle, app),
        TuiView::Plugins => draw_plugins_view(frame, middle, app),
        TuiView::ToolsSkills => draw_tools_skills_view(frame, middle, app),
        TuiView::Connectors => draw_connectors_view(frame, middle, app),
        TuiView::Webhooks => draw_webhooks_view(frame, middle, app),
        TuiView::Suggestions => draw_suggestions_view(frame, middle, app),
        TuiView::MemoryChats => draw_memory_chats_view(frame, middle, app),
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
    }
}

fn draw_tab_bar(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let max_w = usize::from(area.width);
    if max_w == 0 {
        return;
    }
    let compact = max_w < 104;
    let items: Vec<(TuiView, String, Style)> = TuiView::ALL
        .iter()
        .copied()
        .map(|view| {
            let active = view == app.active_view;
            let needs_badge = if view == TuiView::Tasks && app.counts.needs_confirm > 0 {
                format!("({})", app.counts.needs_confirm)
            } else {
                String::new()
            };
            let label = if compact {
                format!(
                    "[{}]{}{needs_badge}",
                    view.index(),
                    view.short_title(app.lang)
                )
            } else {
                format!("[{}] {}{needs_badge}", view.index(), view.title(app.lang))
            };
            let style = if active {
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else if view == TuiView::Tasks && app.counts.needs_confirm > 0 {
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Gray)
            };
            (view, format!(" {label} "), style)
        })
        .collect();

    let widths: Vec<usize> = items
        .iter()
        .map(|(_, s, _)| Span::raw(s.as_str()).width())
        .collect();
    let total_w: usize = widths.iter().sum::<usize>() + widths.len().saturating_sub(1);

    let (start, end, has_left, has_right) = if total_w <= max_w {
        (0usize, items.len(), false, false)
    } else {
        // L9: window tabs horizontally around the active view so all 12 tabs stay reachable at 80x24.
        let active_idx = items
            .iter()
            .position(|(v, _, _)| *v == app.active_view)
            .unwrap_or(0);
        let arrow_w = 2usize; // "◀ " or " ▶"
        let budget = max_w.saturating_sub(arrow_w * 2);
        let mut s = active_idx;
        let mut e = active_idx + 1;
        let mut used = widths[active_idx];
        loop {
            let mut grew = false;
            if e < items.len() && used + 1 + widths[e] <= budget {
                used += 1 + widths[e];
                e += 1;
                grew = true;
            }
            if s > 0 && used + 1 + widths[s - 1] <= budget {
                used += 1 + widths[s - 1];
                s -= 1;
                grew = true;
            }
            if !grew {
                break;
            }
        }
        (s, e, s > 0, e < items.len())
    };

    let mut spans = Vec::new();
    if has_left {
        spans.push(Span::styled("◀ ", Style::default().fg(Color::DarkGray)));
    }
    for (i, (_, label, style)) in items[start..end].iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" ", Style::default()));
        }
        spans.push(Span::styled(label.clone(), *style));
    }
    if has_right {
        spans.push(Span::styled(" ▶", Style::default().fg(Color::DarkGray)));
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
    let title = truncate_width(&sanitize_tui_text(&task.title), title_budget);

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
                sanitize_tui_text(&task.title),
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(Span::styled(
            sanitize_tui_text(&format!(
                "{} | {provider}/{model} | think:{eff_think} | {latency} | fallbacks:{}",
                task.mode, task.fallback_count
            )),
            Style::default().fg(Color::DarkGray),
        )),
    ];

    if let Some(note) = &task.thinking_note {
        lines.push(Line::from(Span::styled(
            format!("note: {}", sanitize_tui_text(note)),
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
        sanitize_tui_text(question),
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
            format!("{prefix}{}. {}", idx + 1, sanitize_tui_text(option)),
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
    for line in sanitize_tui_text(&task.prompt).lines() {
        lines.push(Line::from(line.to_string()));
    }
    if task.prompt.is_empty() {
        lines.push(Line::from(Span::styled(
            "(empty)",
            Style::default().fg(Color::DarkGray),
        )));
    }

    lines.push(Line::from(""));

    if let Some(ref ws) = task.execution_options.workspace_override {
        lines.push(Line::from(Span::styled(
            format!("Workspace: {}", redact_workspace_display(ws)),
            Style::default().fg(Color::DarkGray),
        )));
    }

    if let Some(resp) = &task.result_text {
        lines.push(Line::from(Span::styled(
            "Response:",
            Style::default()
                .fg(Color::Green)
                .add_modifier(Modifier::BOLD),
        )));
        for line in sanitize_tui_text(resp).lines() {
            lines.push(Line::from(line.to_string()));
        }
    } else if let Some(err) = &task.error_text {
        lines.push(Line::from(Span::styled(
            "Error:",
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));
        for line in sanitize_tui_text(err).lines() {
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
                    format!("[{}] ", sanitize_tui_text(label)),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(sanitize_tui_text(&ev.message), msg_style),
            ])
        })
        .collect();

    let log = Paragraph::new(lines)
        .wrap(Wrap { trim: false })
        .block(block);
    frame.render_widget(log, area);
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
        let lbl = if compact {
            flt.short_label(app.lang)
        } else {
            flt.label(app.lang)
        };
        filter_spans.push(Span::styled(format!(" {lbl} "), style));
        filter_spans.push(Span::raw(" "));
    }
    let hint = match (app.lang, compact) {
        (TuiLang::Ko, true) => "[f]필터 [1-3]승인 [x]취소 [r]갱신",
        (TuiLang::Ko, false) => "[f] 필터  [1/2/3] 승인  [x] 취소  [r] 새로고침",
        (TuiLang::En, true) => "[f]Filter [1-3]OK [x]Cancel [r]Ref",
        (TuiLang::En, false) => "[f] Filter  [1/2/3] Confirm  [x] Cancel  [r] Refresh",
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
    let title = if app.lang == TuiLang::Ko {
        format!(" 작업·확인함 ({}) ", filtered.len())
    } else {
        format!(" Tasks & Queue ({}) ", filtered.len())
    };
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
            .map(|t| render_task_row(t, app.spinner_char(), inner_w))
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
        " 스킬 승인 (HITL) — [a] 승인 · [d] 거절 · [u] 격리 복구 · [r] 새로고침 "
    } else {
        " Skills HITL — [a] Approve · [d] Reject · [u] Restore · [r] Refresh "
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(truncate_width(title, area.width.saturating_sub(2) as usize));

    let Some(ov) = app.evolve_overview.as_ref() else {
        let msg = if app.lang == TuiLang::Ko {
            "스킬 승인 데이터를 불러오는 중..."
        } else {
            "Loading skills overview..."
        };
        frame.render_widget(Paragraph::new(msg).block(block), area);
        return;
    };

    let mut lines: Vec<Line<'_>> = Vec::new();
    let mut selected_line = 0usize;
    let hdr_pending = if app.lang == TuiLang::Ko {
        format!("대기 중인 승인 ({})", ov.skills.pending_confirm.len())
    } else {
        format!("Pending Confirm ({})", ov.skills.pending_confirm.len())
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
                "  (대기 항목 없음)"
            } else {
                "  (none pending)"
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
        let (d3, rub, verdict) = match card.eval.as_ref() {
            Some(ev) => (
                format!("{}bps", ev.d3_stage2_preserved_bps),
                format!("{}bps", ev.rubric_score_bps),
                if ev.passed { "PASS" } else { "FAIL" },
            ),
            None => ("-".into(), "-".into(), "NO-EVAL"),
        };
        let row = format!(
            "{} {} | sha256:{} | D3:{} | rubric:{} | {}",
            if sel { "▸" } else { " " },
            sanitize_tui_text(&card.record.name),
            if sha_ok { "OK" } else { "MISMATCH" },
            d3,
            rub,
            verdict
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

    lines.push(Line::from(""));
    let hdr_q = if app.lang == TuiLang::Ko {
        format!("격리된 스킬 ({})", ov.skills.quarantined.len())
    } else {
        format!("Quarantined ({})", ov.skills.quarantined.len())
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
                "  (격리 항목 없음)"
            } else {
                "  (none quarantined)"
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
            "{} {} | state:{} | grace:{}/{}d",
            if sel { "▸" } else { " " },
            sanitize_tui_text(&card.record.name),
            sanitize_tui_text(&card.record.state),
            card.quarantine_grace_days_elapsed,
            card.quarantine_grace_min_days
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

    let scroll_y = scroll_offset_for_row(selected_line, area.height.saturating_sub(2), lines.len());
    frame.render_widget(
        Paragraph::new(lines).scroll((scroll_y, 0)).block(block),
        area,
    );
}

fn draw_ontology_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = if app.lang == TuiLang::Ko {
        " 지식·온톨로지 — [r] 롤백 요청 · [y] 확정 · [n/Esc] 취소 "
    } else {
        " Knowledge & Ontology — [r] Arm Rollback · [y] Confirm · [n/Esc] Cancel "
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(truncate_width(title, area.width.saturating_sub(2) as usize));

    let Some(ov) = app.evolve_overview.as_ref() else {
        frame.render_widget(
            Paragraph::new("Loading ontology overview...").block(block),
            area,
        );
        return;
    };
    let d = &ov.ontology.drift;
    let st = &ov.ontology.kg_storage;
    let mut lines = vec![
        Line::from(Span::styled(
            format!(
                "types:{}  candidates:{}  predicates:{}  entities:{}  edges:{}",
                d.active_types, d.candidate_types, d.active_predicates, d.entities, d.relations
            ),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            "drift:{:.3}/{:.3} ({})  storage:{:.1}% ({}/{})B  violations:{}",
            d.drift_score,
            d.drift_threshold,
            if d.drift_halted { "HALTED" } else { "OK" },
            st.usage_percent,
            st.total_bytes,
            st.max_bytes,
            d.violations.len()
        )),
    ];
    if let Some(ver) = app.pending_rollback_version {
        let banner = if app.lang == TuiLang::Ko {
            format!("⚠ 롤백 대기: v{ver} — [y] 확정 또는 [n]/Esc 취소 (2단계 보호)")
        } else {
            format!("⚠ Rollback armed: v{ver} — press [y] to confirm or [n]/Esc to cancel (2-step)")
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
            format!("스냅샷 ({})", d.snapshots.len())
        } else {
            format!("Snapshots ({})", d.snapshots.len())
        },
        Style::default().add_modifier(Modifier::BOLD),
    )));
    if d.snapshots.is_empty() {
        lines.push(Line::from(Span::styled(
            if app.lang == TuiLang::Ko {
                "  (스냅샷 없음)"
            } else {
                "  (no ontology snapshots)"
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
            "{} v{} | {} | drift:{:.3}",
            if sel { "▸" } else { " " },
            snap.version,
            sanitize_tui_text(&snap.label),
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

    let scroll_y = scroll_offset_for_row(selected_line, area.height.saturating_sub(2), lines.len());
    frame.render_widget(
        Paragraph::new(lines).scroll((scroll_y, 0)).block(block),
        area,
    );
}

fn draw_agents_jev_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(area);

    let top_title = if app.lang == TuiLang::Ko {
        " OAuth·API 프로바이더 (직접 CLI / 자격증명 볼트) — [↑↓] 이동 · [←→] 계정 · [Enter] 전환 · [r] 새로고침 · [s] 동기화 "
    } else {
        " OAuth & API Providers — [↑↓] Agent · [←→] Acct · [Enter] Switch · [r] Refresh · [s] Sync "
    };
    let top_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(truncate_width(
            top_title,
            chunks[0].width.saturating_sub(2) as usize,
        ));

    let top_inner_h = chunks[0].height.saturating_sub(2);
    let show_pinned_footer = top_inner_h >= 4;
    let footer_h = if show_pinned_footer { 2 } else { 0 };
    let list_area = Rect {
        x: chunks[0].x + 1,
        y: chunks[0].y + 1,
        width: chunks[0].width.saturating_sub(2),
        height: top_inner_h.saturating_sub(footer_h),
    };
    let footer_area = Rect {
        x: chunks[0].x + 1,
        y: chunks[0].y + 1 + list_area.height,
        width: chunks[0].width.saturating_sub(2),
        height: footer_h,
    };
    let mut footer_lines: Vec<Line<'_>> = Vec::new();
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
            let disc = ag
                .models
                .iter()
                .filter(|m| m.available && m.source == jeo_bot_types::ModelSource::Discovered)
                .count();
            let cat = avail.saturating_sub(disc);
            let active_acct = ag
                .managed_accounts
                .iter()
                .find(|m| m.active)
                .map(|m| m.label.as_str())
                .or(ag.active_managed_account.as_deref())
                .unwrap_or("System default");
            let cursor_acct = if sel {
                ag.managed_accounts
                    .get(app.account_cursor)
                    .map(|m| format!("[< {} >]", sanitize_tui_text(&m.label)))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let badge = if ag.logged_in {
                "ON"
            } else if ag.installed {
                "OUT"
            } else {
                "NO"
            };
            let kind_tag = if ag.is_acp { "[ACP]" } else { "[OAuth]" };
            let in_cd = ag.managed_accounts.iter().any(|m| m.in_cooldown);
            let flags = match (ag.auto_switch_eligible, in_cd) {
                (true, true) => "AS!CD",
                (true, false) => "AS",
                (false, true) => "CD",
                (false, false) => "",
            };
            let line = format!(
                "{} {:<7} {:<9} {:<3} {:<5} acct:{:<9} m:{} (D:{}/C:{}) {}",
                if sel { "▸" } else { " " },
                kind_tag,
                truncate_width(ag.agent.as_str(), 9),
                badge,
                flags,
                truncate_width(&sanitize_tui_text(active_acct), 9),
                avail,
                disc,
                cat,
                cursor_acct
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
                        "── API·로컬 프로바이더 (CLI: jeo-bot provider set <p> --api-key-stdin) ──"
                    } else {
                        "── API & Local Providers (jeo-bot provider set <p> --api-key-stdin) ──"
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
                let state_tag = if ap.available {
                    "ON"
                } else if ap.configured {
                    "CFG"
                } else {
                    "OFF"
                };
                let sec_tag = match (ap.allow_local, ap.key_origin_bound) {
                    (true, true) => "LOCAL·BND",
                    (true, false) => "LOCAL",
                    (false, true) => "BOUND",
                    (false, false) => "",
                };
                let line = format!(
                    "{} {:<7} {:<13} {:<3} {:<9} {:<9} {}",
                    if sel { "▸" } else { " " },
                    kind_tag,
                    truncate_width(&ap.provider, 13),
                    state_tag,
                    sec_tag,
                    truncate_width(&sanitize_tui_text(&ap.auth_source), 9),
                    truncate_width(&sanitize_tui_text(&ap.default_model), 20)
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
            let caps = &sel_ag.capabilities;
            let cap_line = if app.lang == TuiLang::Ko {
                format!(
                    "기능: {} fork:{} rewind:{} compact:{} resume:{} steer:{}",
                    caps.protocol,
                    caps.fork.as_str(),
                    if caps.rewind { "Y" } else { "N" },
                    if caps.compact { "Y" } else { "N" },
                    if caps.resume { "Y" } else { "N" },
                    caps.steering.as_str()
                )
            } else {
                format!(
                    "Caps: {} fork:{} rewind:{} compact:{} resume:{} steer:{}",
                    caps.protocol,
                    caps.fork.as_str(),
                    if caps.rewind { "Y" } else { "N" },
                    if caps.compact { "Y" } else { "N" },
                    if caps.resume { "Y" } else { "N" },
                    caps.steering.as_str()
                )
            };
            footer_lines.push(Line::from(Span::styled(
                truncate_width(&cap_line, max_w),
                Style::default().fg(Color::DarkGray),
            )));
            let add_hint = if sel_ag.agent == jeo_bot_types::CliAgentKind::Jeo {
                "Add: jeo-bot account add --agent jeo --provider anthropic --label work".to_string()
            } else {
                format!(
                    "Add: jeo-bot account add --agent {} --label work",
                    sel_ag.agent.as_str()
                )
            };
            footer_lines.push(Line::from(Span::styled(
                truncate_width(&add_hint, max_w),
                Style::default().fg(Color::Cyan),
            )));
        } else if let Some(sel_ap) = app
            .agent_cursor
            .checked_sub(snap.agents.len())
            .and_then(|idx| app.api_providers.get(idx))
        {
            let set_hint = if sel_ap.provider == "ollama" {
                "Set: jeo-bot provider set ollama --base-url http://127.0.0.1:11434".to_string()
            } else {
                format!(
                    "Set: jeo-bot provider set {} --api-key-stdin",
                    sel_ap.provider
                )
            };
            footer_lines.push(Line::from(Span::styled(
                truncate_width(&set_hint, max_w),
                Style::default().fg(Color::Cyan),
            )));
        }
    } else {
        top_lines.push(Line::from(
            "Loading agents snapshot... (press r to refresh)",
        ));
    }
    let agents_scroll_y =
        scroll_offset_for_row(selected_agent_line, list_area.height, top_lines.len());
    frame.render_widget(top_block, chunks[0]);
    frame.render_widget(
        Paragraph::new(top_lines).scroll((agents_scroll_y, 0)),
        list_area,
    );
    if show_pinned_footer && !footer_lines.is_empty() {
        frame.render_widget(Paragraph::new(footer_lines), footer_area);
    }

    let bot_title = if app.lang == TuiLang::Ko {
        " JEV 라우팅 · RTK 압축 · Receipt v2 "
    } else {
        " JEV Routing · RTK Compression · Receipt v2 "
    };
    let bot_block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(Color::DarkGray))
        .title(bot_title);

    let mut bot_lines: Vec<Line<'_>> = Vec::new();
    if let Some(ov) = app.evolve_overview.as_ref() {
        let j = &ov.jev;
        let max_w = chunks[1].width.saturating_sub(4) as usize;
        bot_lines.push(Line::from(Span::styled(
            truncate_width(
                &format!(
                    "mode:{}  backend:{}  review_on_error:{}",
                    sanitize_tui_text(&j.mode),
                    sanitize_tui_text(&j.backend),
                    sanitize_tui_text(&j.review_on_error),
                ),
                max_w,
            ),
            Style::default(),
        )));
        bot_lines.push(Line::from(Span::styled(
            truncate_width(
                &format!(
                    "breakers:{}  receipts:{}  decisions:{}",
                    j.breakers.len(),
                    j.receipt_entries.len(),
                    j.recent_decisions.len(),
                ),
                max_w,
            ),
            Style::default(),
        )));
        bot_lines.push(Line::from(format!(
            "RTK runs:{}  saved:{}B ({}%)  est_tokens_saved:{}",
            j.rtk.total_runs,
            j.rtk.total_omitted_bytes,
            j.rtk.savings_percent,
            j.rtk.estimated_tokens_saved
        )));
        for dec in j.recent_decisions.iter().rev().take(3) {
            let txt = format!(
                "  decision: {} -> {} ({}ms)",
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
                truncate_width(&format!("  receipt_v2: {}", sanitize_tui_text(hash)), max_w),
                Style::default().fg(Color::DarkGray),
            )));
        }
    } else {
        bot_lines.push(Line::from("Loading JEV & RTK overview..."));
    }
    frame.render_widget(Paragraph::new(bot_lines).block(bot_block), chunks[1]);
}

fn draw_cua_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = if app.lang == TuiLang::Ko {
        " 브라우저·CUA 게이트 — [r] 새로고침 · [↑↓] 스크롤 "
    } else {
        " Browser & CUA Gate — [r] Refresh · [↑↓] Scroll "
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(truncate_width(title, area.width.saturating_sub(2) as usize));

    let Some(ov) = app.evolve_overview.as_ref() else {
        frame.render_widget(
            Paragraph::new("Loading CUA gate status...").block(block),
            area,
        );
        return;
    };
    let c = &ov.cua;
    let state_txt = if c.enabled {
        "ENABLED"
    } else {
        "DISABLED (Opt-in Required)"
    };
    let cov = c
        .receipt_coverage_pct
        .map(|p| format!("{p}%"))
        .unwrap_or_else(|| "—".to_string());
    let mut lines = vec![
        Line::from(Span::styled(
            format!("State: {state_txt}"),
            Style::default()
                .fg(if c.enabled {
                    Color::Green
                } else {
                    Color::Yellow
                })
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            "Limits: {}/min  max_steps:{}  max_repeats:{}  receipt_coverage:{}",
            c.max_actions_per_min, c.max_steps, c.max_repeats, cov
        )),
        Line::from(format!(
            "Counts: allowed:{}  denied:{}  needs_confirm:{}  evaluated:{}",
            c.allowed_count, c.denied_count, c.needs_confirm_count, c.evaluated_count
        )),
        Line::from(""),
        Line::from(Span::styled(
            if app.lang == TuiLang::Ko {
                "최근 허용/거부 감사 기록"
            } else {
                "Recent Allow/Deny Audit Entries"
            },
            Style::default().add_modifier(Modifier::BOLD),
        )),
    ];
    let max_w = area.width.saturating_sub(4) as usize;
    for entry in c.recent_denials.iter().take(6) {
        let s = serde_json::to_string(entry).unwrap_or_default();
        lines.push(Line::from(Span::styled(
            truncate_width(&format!("  DENY {}", sanitize_tui_text(&s)), max_w),
            Style::default().fg(Color::Red),
        )));
    }
    for entry in c.recent_receipts.iter().take(6) {
        let s = serde_json::to_string(entry).unwrap_or_default();
        lines.push(Line::from(Span::styled(
            truncate_width(&format!("  OK   {}", sanitize_tui_text(&s)), max_w),
            Style::default().fg(Color::Green),
        )));
    }
    if c.recent_denials.is_empty() && c.recent_receipts.is_empty() {
        lines.push(Line::from(Span::styled(
            "  (no CUA audit entries yet)",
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
            " Alt+1..6/F1..F6 Views · Ctrl+B Bot · Ctrl+M Mode · Tab Focus · / Cmds ",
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

fn draw_items_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = match app.lang {
        TuiLang::En => " Items Inbox & Needs You Decisions (1..8 select, Enter submit, r refresh) ",
        TuiLang::Ko => " 아이템 수신함 · 승인 결정 카드 (1..8 선택, Enter 제출, r 새로고침) ",
    };
    let mut lines: Vec<Line<'_>> = Vec::new();
    if app.items.is_empty() {
        lines.push(Line::from(Span::styled(
            match app.lang {
                TuiLang::En => "No items yet. Use `jeo-bot item add <title>`.",
                TuiLang::Ko => "등록된 아이템이 없습니다.",
            },
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        for (idx, it) in app.items.iter().enumerate() {
            let marker = if idx == app.item_cursor { ">" } else { " " };
            lines.push(Line::from(vec![
                Span::styled(
                    format!("{marker} #{} [{} v{}] ", it.id, it.status, it.version),
                    Style::default().fg(if it.status == jeo_bot_types::ItemState::NeedsYou {
                        Color::Yellow
                    } else {
                        Color::Cyan
                    }),
                ),
                Span::raw(sanitize_tui_text(&it.title)),
            ]));
        }
        if let Some(detail) = app.active_item_detail() {
            if let Some(q) = detail.questions.iter().find(|q| q.status == "open") {
                lines.push(Line::from(""));
                lines.push(Line::from(Span::styled(
                    format!("Q (#{}): {}", detail.item.id, sanitize_tui_text(&q.prompt)),
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD),
                )));
                for (oi, opt) in q.options.iter().enumerate() {
                    let n = (oi + 1) as u32;
                    let checked = if app.item_multi_selected.contains(&n) {
                        "[x]"
                    } else if oi == app.item_option_cursor {
                        "[>]"
                    } else {
                        "[ ]"
                    };
                    let rec = if q.recommended == Some(n) { " *" } else { "" };
                    lines.push(Line::from(format!(
                        "  {checked} {n}. {}{rec}",
                        sanitize_tui_text(opt)
                    )));
                }
            }
        }
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(title);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_orch_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = match app.lang {
        TuiLang::En => " Worktrees, Workers (Live/Exited/Unverifiable) & Agent Mail ",
        TuiLang::Ko => " 워크트리 · 워커 생존성 · Agent Mail 피드 ",
    };
    let mut lines: Vec<Line<'_>> = Vec::new();
    lines.push(Line::from(Span::styled(
        match app.lang {
            TuiLang::En => format!("Worktrees: {}", app.worktrees.len()),
            TuiLang::Ko => format!("워크트리: {}", app.worktrees.len()),
        },
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));
    for wt in app.worktrees.iter().take(6) {
        lines.push(Line::from(format!(
            "  {} branch={} dirty={}",
            wt.managed.as_ref().map(|m| m.name.as_str()).unwrap_or("-"),
            wt.branch.as_deref().unwrap_or("-"),
            wt.dirty
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        match app.lang {
            TuiLang::En => format!("Workers: {}", app.workers.len()),
            TuiLang::Ko => format!("워커: {}", app.workers.len()),
        },
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));
    for w in app.workers.iter().take(8) {
        let color = match w.liveness {
            jeo_bot_types::LivenessVerdict::Live => Color::Green,
            jeo_bot_types::LivenessVerdict::Unverifiable => Color::Yellow,
            jeo_bot_types::LivenessVerdict::Exited => Color::DarkGray,
        };
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {} [{}] ", w.id, w.liveness),
                Style::default().fg(color),
            ),
            Span::raw(format!("{} d={}", w.state, w.delegation_depth)),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        match app.lang {
            TuiLang::En => format!("Mail: {}", app.agent_mail.len()),
            TuiLang::Ko => format!("메일: {}", app.agent_mail.len()),
        },
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));
    for m in app.agent_mail.iter().take(8) {
        lines.push(Line::from(format!(
            "  #{} [{} / {}] {} -> {} | {}",
            m.id,
            m.priority,
            m.kind,
            m.from_addr,
            m.to_addr,
            sanitize_tui_text(&m.subject)
        )));
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(title);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_automations_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = match app.lang {
        TuiLang::En => " Automations & Waits (/watch-pr <owner/repo#n>) ",
        TuiLang::Ko => " 자동화 및 대기 (/watch-pr <owner/repo#n>) ",
    };
    let mut lines: Vec<Line<'_>> = Vec::new();
    if app.automations.is_empty() {
        lines.push(Line::from(Span::styled(
            match app.lang {
                TuiLang::En => "No automations configured.",
                TuiLang::Ko => "등록된 자동화가 없습니다.",
            },
            Style::default().fg(Color::DarkGray),
        )));
    } else {
        for a in &app.automations {
            lines.push(Line::from(format!(
                "  {} [{} / {}] {} (runs={})",
                a.id,
                a.kind,
                a.status,
                sanitize_tui_text(&a.name),
                a.run_count
            )));
        }
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(title);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_sessions_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = match app.lang {
        TuiLang::En => " Persistent Multi-Turn Provider Sessions ",
        TuiLang::Ko => " 지속형 멀티턴 프로바이더 세션 ",
    };
    let mut lines: Vec<Line<'_>> = Vec::new();
    if app.sessions.is_empty() {
        lines.push(Line::from(match app.lang {
            TuiLang::En => "No persistent sessions. Run `jeo-bot session start --bot <slug>`.",
            TuiLang::Ko => {
                "지속형 세션이 없습니다. `jeo-bot session start --bot <slug>`를 실행하세요."
            }
        }));
    } else {
        for s in app.sessions.iter().take(20) {
            lines.push(Line::from(format!(
                "  {} [{}] @{} {} turns={}",
                s.id, s.state, s.bot_slug, s.provider, s.turn_count
            )));
        }
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(title);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_plugins_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = match app.lang {
        TuiLang::En => " Plugins v2 Registry & Integrity ",
        TuiLang::Ko => " 플러그인 v2 레지스트리 · 무결성 ",
    };
    let mut lines: Vec<Line<'_>> = Vec::new();
    if app.plugins.is_empty() {
        lines.push(Line::from(match app.lang {
            TuiLang::En => "No plugins installed. Run `jeo-bot plugin install <dir>`.",
            TuiLang::Ko => {
                "설치된 플러그인이 없습니다. `jeo-bot plugin install <dir>`를 실행하세요."
            }
        }));
    } else {
        for p in app.plugins.iter().take(20) {
            lines.push(Line::from(format!(
                "  {} v{} [{}] tier={}",
                p.plugin_key, p.version, p.state, p.execution_tier
            )));
        }
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(title);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_tools_skills_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = match app.lang {
        TuiLang::En => " Bot MCP Tools & Standalone Skills ",
        TuiLang::Ko => " 봇 MCP 도구 · 독립형 스킬 ",
    };
    let mut lines: Vec<Line<'_>> = Vec::new();
    lines.push(Line::from(Span::styled(
        format!("MCP Tools: {}", app.bot_tools.len()),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));
    for t in app.bot_tools.iter().take(10) {
        lines.push(Line::from(format!(
            "  {} / {} [{}] gen={}",
            t.bot_slug, t.server_name, t.transport, t.revocation_generation
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        format!("Standalone Skills: {}", app.standalone_skills.len()),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));
    for s in app.standalone_skills.iter().take(10) {
        lines.push(Line::from(format!(
            "  {} [{}] toon={}B",
            s.name, s.source, s.toon_bytes
        )));
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(title);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_connectors_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = match app.lang {
        TuiLang::En => " Standalone Multi-Plane Connectors ",
        TuiLang::Ko => " 독립형 멀티플레인 커넥터 ",
    };
    let mut lines: Vec<Line<'_>> = Vec::new();
    lines.push(Line::from(Span::styled(
        match app.lang {
            TuiLang::En => {
                "Enforced: Who-can-ask gate, caps (8/conn, 7 Discord), leave-thread journal"
            }
            TuiLang::Ko => {
                "강제: 질문 권한 게이트, 한도(8개/커넥터, Discord 7), 스레드 나가기 저널"
            }
        },
        Style::default().fg(Color::Green),
    )));
    if app.connectors.is_empty() {
        lines.push(Line::from(match app.lang {
            TuiLang::En => "No connectors configured. Run `jeo-bot connector add`.",
            TuiLang::Ko => "설정된 커넥터가 없습니다. `jeo-bot connector add`를 실행하세요.",
        }));
    } else {
        for b in app.connectors.iter().take(16) {
            lines.push(Line::from(format!(
                "  @{} {} [{}] on={} members={}",
                b.bot_slug,
                b.kind,
                b.workspace_id,
                b.enabled,
                b.members.len()
            )));
        }
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(title);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_webhooks_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = match app.lang {
        TuiLang::En => " Signed Webhooks & Ledger FSM ",
        TuiLang::Ko => " 서명 웹훅 · 원장 FSM ",
    };
    let mut lines: Vec<Line<'_>> = Vec::new();
    lines.push(Line::from(Span::styled(
        match app.lang {
            TuiLang::En => "HMAC-SHA256 | 100 KiB cap | Secrets and URLs withheld",
            TuiLang::Ko => "HMAC-SHA256 | 100 KiB 한도 | 시크릿·URL 비표시",
        },
        Style::default().fg(Color::Yellow),
    )));
    if app.webhooks.is_empty() {
        lines.push(Line::from(match app.lang {
            TuiLang::En => "No webhooks registered. Run `jeo-bot webhooks create`.",
            TuiLang::Ko => "등록된 웹훅이 없습니다. `jeo-bot webhooks create`를 실행하세요.",
        }));
    } else {
        for h in app.webhooks.iter().take(16) {
            lines.push(Line::from(format!(
                "  {} @{} {} [{}] rev={} ep={} gen={}",
                h.hook_id,
                h.bot_slug,
                h.adapter,
                h.state.as_str(),
                h.rev,
                h.epoch,
                h.key_generation
            )));
        }
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(title);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_suggestions_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = match app.lang {
        TuiLang::En => " Look-Around & Suggestions ",
        TuiLang::Ko => " 둘러보기 · 제안 ",
    };
    let mut lines: Vec<Line<'_>> = Vec::new();
    lines.push(Line::from(Span::styled(
        match app.lang {
            TuiLang::En => {
                "Enforced read-only allowlist (no shell syntax, gh/git write flags blocked)"
            }
            TuiLang::Ko => "강제 읽기 전용 허용목록 (셸 문법 및 gh/git 쓰기 플래그 차단)",
        },
        Style::default().fg(Color::Cyan),
    )));
    if app.suggestions.is_empty() {
        lines.push(Line::from(match app.lang {
            TuiLang::En => "No suggestions yet. Run `jeo-bot bot look-around run`.",
            TuiLang::Ko => "아직 제안이 없습니다. `jeo-bot bot look-around run`을 실행하세요.",
        }));
    } else {
        for s in app.suggestions.iter().take(14) {
            lines.push(Line::from(format!(
                "  {} @{} [{:?}] {}",
                s.id, s.bot_slug, s.status, s.title
            )));
        }
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(title);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
}

fn draw_memory_chats_view(frame: &mut Frame<'_>, area: Rect, app: &TuiApp) {
    let title = match app.lang {
        TuiLang::En => " Memory Tidy-Up, Home Chats & Visuals ",
        TuiLang::Ko => " 기억 정리 · 개인 대화방 · 시각화 ",
    };
    let mut lines: Vec<Line<'_>> = Vec::new();
    lines.push(Line::from(Span::styled(
        format!(
            "Home Chats: {} | History(90d): {} | Visuals: {}",
            app.home_chats.len(),
            app.memory_history.len(),
            app.inline_visuals.len()
        ),
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD),
    )));
    for c in app.home_chats.iter().take(6) {
        lines.push(Line::from(format!(
            "  chat {} @{} person={} {}",
            c.id, c.bot_slug, c.person_id, c.title
        )));
    }
    for h in app.memory_history.iter().take(6) {
        lines.push(Line::from(format!(
            "  mem {} [{}] undo={} {}",
            h.id, h.op, h.undoable, h.fact_text
        )));
    }
    for v in app.inline_visuals.iter().take(4) {
        lines.push(Line::from(format!("  visual {v}")));
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(pane_border_style(app.focus == FocusPane::Main))
        .title(title);
    frame.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        area,
    );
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
