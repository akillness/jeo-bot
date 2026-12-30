//! `/team` in the TUI: the open team runs, and the owner's answers to them.

use super::{item_line, parked_tasks, questions, short, troubles, Answer, TuiRuns};
use crate::team::open_runs;
use crate::tui::render::sanitize_tui_text;
use crate::tui::state::{TuiLang, TuiView};
use crate::tui::TuiApp;
use jeo_bot_bots::BotOrchestrator;
use jeo_bot_types::{DelegationRun, DelegationState};

impl TuiRuns {
    /// `/team [<run>] [approve | cancel | <part> done|retry|stop]`.
    pub(crate) fn command(&mut self, orch: &BotOrchestrator, app: &mut TuiApp, arg: &str) {
        let ko = app.lang == TuiLang::Ko;
        let say = |en: &str, kor: &str| if ko { kor } else { en }.to_string();
        let mut words: Vec<&str> = arg.split_whitespace().collect();
        let mut open = match open_runs(orch) {
            Ok(open) => open,
            Err(e) => {
                app.notice = Some(e);
                return;
            }
        };
        if words.first().is_some_and(|w| w.starts_with("run-")) {
            let id = words.remove(0);
            open.retain(|r| r.id == id);
        }
        if open.is_empty() {
            app.notice = Some(say("No team run is open.", "진행 중인 팀 작업이 없습니다."));
            return;
        }
        let mut done = say("Open team runs:", "진행 중인 팀 작업:");
        if !words.is_empty() {
            let Some(answer) = Answer::parse(&words) else {
                app.notice = Some(say(
                    "Use /team, /team approve, /team cancel or /team <part> done|retry|stop",
                    "/team, /team approve, /team cancel, /team <part> done|retry|stop 중 하나를 쓰세요",
                ));
                return;
            };
            open.retain(|r| answer.fits(r));
            let run = match open.as_slice() {
                [run] => run,
                [] => {
                    app.notice = Some(say(
                        "Nothing waits for that. /team shows what is open.",
                        "그 답을 기다리는 일이 없습니다. /team으로 확인하세요.",
                    ));
                    return;
                }
                [first, ..] => {
                    let arg = words.join(" ");
                    app.notice = Some(say(
                        &format!("Several runs are open. Name one: /team {} {arg}", first.id),
                        &format!(
                            "여러 작업이 열려 있습니다. 하나를 정하세요: /team {} {arg}",
                            first.id
                        ),
                    ));
                    return;
                }
            };
            if let Err(e) = answer.give(orch, &run.id) {
                app.notice = Some(e);
                return;
            }
            done = match answer {
                Answer::Approve => say("The plan starts.", "계획을 시작합니다."),
                Answer::Cancel => say("Cancelled:", "취소했습니다:"),
                Answer::Part(..) => say("Your answer is noted:", "답을 전했습니다:"),
            };
            done += &format!(" {}", run.id);
        } else {
            let ids: Vec<&str> = open.iter().map(|r| r.id.as_str()).collect();
            done += &format!(" {}", ids.join(", "));
        }
        // From now on also the runs that were started elsewhere.
        for run in &open {
            if !self.open.contains(&run.id) {
                self.open.push(run.id.clone());
            }
        }
        if words.first() != Some(&"cancel") && !self.put_card(orch, app) && words.is_empty() {
            // Without a task there is no place for the card yet: say the question itself.
            let asks = |r| {
                questions(
                    r,
                    ko,
                    &format!("/team {} approve", r.id),
                    &format!("/team {}", r.id),
                )
            };
            if let Some(ask) = open.iter().flat_map(asks).next() {
                done = ask;
            }
        }
        app.notice = Some(done);
    }

    /// Show the open runs in the main pane, with the newest task of the team.
    fn put_card(&mut self, orch: &BotOrchestrator, app: &mut TuiApp) -> bool {
        let open = open_runs(orch).unwrap_or_default();
        let newest = |run: &DelegationRun| {
            let parts = run.items.iter().rev().find_map(|i| i.task_id);
            parts.or(run.plan_task_id)
        };
        if let Ok(tasks) = orch.list_tasks(None, None, 50) {
            app.replace_tasks(tasks);
        }
        let Some((task, at)) = open.iter().filter_map(newest).find_map(|id| {
            let at = app.tasks.iter().position(|t| t.id == id)?;
            Some((id, at))
        }) else {
            return false;
        };
        self.drop_card(app);
        let text = card(orch, &open, app.lang == TuiLang::Ko);
        app.switch_view(TuiView::Chat);
        (app.selected_task_idx, app.body_scroll) = (at, 0);
        app.team_answers.insert(task, text.clone());
        self.card = Some((task, text));
        true
    }

    /// Take the card away, unless the final answer has replaced it.
    fn drop_card(&mut self, app: &mut TuiApp) {
        if let Some((task, text)) = self.card.take() {
            if app.team_answers.get(&task) == Some(&text) {
                app.team_answers.remove(&task);
            }
        }
    }

    pub(super) fn refresh_card(&mut self, orch: &BotOrchestrator, app: &mut TuiApp) {
        let Some((task, old)) = self.card.clone() else {
            return;
        };
        let open = open_runs(orch).unwrap_or_default();
        if open.is_empty() || app.team_answers.get(&task) != Some(&old) {
            return self.drop_card(app);
        }
        let text = card(orch, &open, app.lang == TuiLang::Ko);
        if text != old {
            app.team_answers.insert(task, text.clone());
            self.card = Some((task, text));
        }
    }
}

/// Every open run: how far it is, and what the owner can type.
fn card(orch: &BotOrchestrator, open: &[DelegationRun], ko: bool) -> String {
    let mut out = Vec::new();
    for run in open {
        let state = run_state(run.state, ko);
        out.push(format!("{} ({state}): {}", run.id, short(&run.request)));
        out.extend(run.items.iter().map(|i| format!("  {}", item_line(i, ko))));
        // One open run needs no name.
        let team = match open {
            [_] => "/team".to_string(),
            _ => format!("/team {}", run.id),
        };
        let asks = questions(run, ko, &format!("{team} approve"), &team);
        out.extend(asks.iter().map(|q| format!("  {q}")));
        out.extend(troubles(run).iter().map(|t| format!("  {t}")));
        for task in parked_tasks(orch, run) {
            let question = task.confirm_question.as_deref().unwrap_or_default();
            out.push(format!("  #{}: {}", task.id, sanitize_tui_text(question)));
            for (i, option) in task.confirm_options.iter().enumerate() {
                out.push(format!("    /confirm {} {}  {option}", task.id, i + 1));
            }
        }
        out.push(match ko {
            true => format!("  멈추려면: {team} cancel"),
            false => format!("  To stop it: {team} cancel"),
        });
    }
    out.join("\n")
}

fn run_state(state: DelegationState, ko: bool) -> &'static str {
    let (en, kor) = match state {
        DelegationState::Planning => ("planning", "계획 중"),
        DelegationState::AwaitingApproval => ("waiting for you", "확인 필요"),
        DelegationState::Running => ("working", "진행 중"),
        DelegationState::Synthesizing => ("writing the answer", "답변 작성 중"),
        DelegationState::Done => ("done", "완료"),
        DelegationState::Failed => ("not finished", "끝내지 못함"),
        DelegationState::Cancelled => ("cancelled", "취소됨"),
    };
    if ko {
        kor
    } else {
        en
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{home, Home};
    use super::*;
    use crate::tui::TuiAction;
    use crossterm::event::KeyCode;
    use jeo_bot_bots::StartRunParams;
    use jeo_bot_store::NewDelegationItem;
    use jeo_bot_types::{DelegationOrigin, ExecutionMode, OwnerQuestion, ThinkingLevel};

    fn tui() -> TuiApp {
        TuiApp::new(
            "jeo",
            true,
            ExecutionMode::Auto,
            ThinkingLevel::Auto,
            "default",
        )
    }

    /// A run as another program may have started it, with one task that it waits for.
    fn run(home: &Home, request: &str) -> String {
        let start = StartRunParams {
            request: request.into(),
            session_id: None,
            origin: DelegationOrigin::Web,
            dry_run: true,
            mock_replies: Default::default(),
            gate: None,
        };
        home.1.start_team_run(start).unwrap().id
    }

    fn planned(home: &Home, id: &str, state: DelegationState) {
        let db = home.1.home.open_db().unwrap();
        let part = NewDelegationItem {
            title: "Rename the photos".into(),
            prompt: "Rename the photos".into(),
            ..NewDelegationItem::default()
        };
        let items = db.insert_delegation_items(id, &[part]).unwrap();
        db.update_delegation_state(id, DelegationState::Planning, state, None, None)
            .unwrap();
        if state == DelegationState::Running {
            db.set_item_owner_question(items[0].id, Some(OwnerQuestion::NoWorker))
                .unwrap();
        }
    }

    /// Type a line into the TUI and carry out what it asks for.
    fn typed(home: &Home, app: &mut TuiApp, runs: &mut TuiRuns, line: &str) -> String {
        for ch in line.chars() {
            app.handle_key(KeyCode::Char(ch).into());
        }
        for action in app.handle_key(KeyCode::Enter.into()) {
            let TuiAction::Team { arg } = action else {
                panic!("{line} is for the team");
            };
            runs.command(&home.1, app, &arg);
        }
        app.notice.clone().unwrap_or_default()
    }

    #[test]
    fn the_tui_answers_open_runs() {
        let home = home();
        let (mut app, mut runs) = (tui(), TuiRuns::default());
        let said = typed(&home, &mut app, &mut runs, "/team");
        assert_eq!(said, "No team run is open.");

        let plan = run(&home, "sort the photos");
        planned(&home, &plan, DelegationState::AwaitingApproval);
        let said = typed(&home, &mut app, &mut runs, "/team");
        assert_eq!(
            said,
            format!("The plan is ready. To start it: /team {plan} approve")
        );
        assert!(typed(&home, &mut app, &mut runs, "/team perhaps").starts_with("Use /team"));
        let said = typed(&home, &mut app, &mut runs, "/team 1 done");
        assert!(said.starts_with("Nothing waits for that"), "{said}");

        // With a second run, only an answer that fits both needs a name.
        let part = run(&home, "rename them");
        planned(&home, &part, DelegationState::Running);
        let said = typed(&home, &mut app, &mut runs, "/team cancel");
        assert!(said.contains(&format!("/team {part} cancel")), "{said}");
        let said = typed(&home, &mut app, &mut runs, "/team approve");
        assert_eq!(said, format!("The plan starts. {plan}"));
        let said = typed(&home, &mut app, &mut runs, "/team 1 stop");
        assert_eq!(said, format!("Your answer is noted: {part}"));
        let answered = home.1.show_team_run(&part).unwrap();
        assert_eq!(answered.items[0].ask_owner, None);

        app.lang = TuiLang::Ko;
        let said = typed(&home, &mut app, &mut runs, &format!("/team {plan} cancel"));
        assert_eq!(said, format!("취소했습니다: {plan}"));
        let over = home.1.show_team_run(&plan).unwrap();
        assert_eq!(over.state, DelegationState::Cancelled);
    }

    #[test]
    fn the_command_is_offered_and_explained() {
        let offered = crate::tui::state::matching_slash_commands("/te");
        assert_eq!(offered[0].name, "/team");
        assert!(crate::format_tui_help().contains("/team"));
    }

    #[test]
    fn the_card_names_the_commands_in_both_languages() {
        let home = home();
        let id = run(&home, "rename the photos");
        planned(&home, &id, DelegationState::Running);
        let open = open_runs(&home.1).unwrap();
        let text = card(&home.1, &open, false);
        for part in [
            &format!("{id} (working): rename the photos"),
            "1. Rename the photos (@-): needs your answer",
            "Answer with: /team 1 retry|stop",
            "/team cancel",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        let text = card(&home.1, &open, true);
        for part in ["진행 중", "답변 필요", "답하려면: /team 1 retry|stop"] {
            assert!(text.contains(part), "{part}: {text}");
        }
        // Two open runs: each command says which one it means.
        let other = run(&home, "another");
        let text = card(&home.1, &open_runs(&home.1).unwrap(), false);
        assert!(text.contains(&format!("/team {id} 1 retry|stop")), "{text}");
        assert!(text.contains(&format!("/team {other} cancel")), "{text}");
    }
}
