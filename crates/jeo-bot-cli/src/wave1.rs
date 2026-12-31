//! Wave 1 CLI handlers:
//! - `jeo-bot worktree create|list|ps|rm|prune [--json]`
//! - `jeo-bot orch run|worker-start|worker-list|worker-status|worker-stop|send|reply|mail [--json]`
//! - `jeo-bot item add|list|show|set|comment|link|answer|done|cancel [--json]`
//! - `jeo-bot automation create|list|show|pause|resume|remove|trigger-options|watch-pr|watch-workflow|tick [--json]`

use crate::{flag_value, has_flag, validate_flags};
use jeo_bot_bots::{
    AskOptions, AutomationCreateRequest, BotOrchestrator, ItemAnswerInput, ItemQuestionDraft,
    ItemSetRequest, MailSendRequest, WorkerStartRequest,
};
use jeo_bot_orch::{
    worktree_assign_bot, worktree_create, worktree_list, worktree_prune, worktree_ps,
    worktree_remove, WorktreeCreateRequest,
};
use jeo_bot_store::BotHome;
use jeo_bot_types::{
    AgentMailKind, AutomationKind, ItemState, MailPriority, WorktreePlacement, WorktreeSetupMode,
};
use serde_json::json;
use std::path::PathBuf;
use std::str::FromStr;

pub(crate) fn handle_worktree(home: &BotHome, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "create" => {
            let name = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .cloned()
                .ok_or_else(|| "usage: jeo-bot worktree create <name> [--repo <dir>] [--branch <b>] [--base-branch <ref>] [--placement new-child|new-top-level] [--setup skip|run] [--bot <slug>] [--root <dir>] [--json]".to_string())?;
            let flags = &rest[1..];
            validate_flags(
                flags,
                &["--json"],
                &[
                    "--repo",
                    "--branch",
                    "--base-branch",
                    "--placement",
                    "--setup",
                    "--bot",
                    "--parent",
                    "--root",
                ],
            )?;
            let repo_dir = flag_value(flags, "--repo")
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
            let placement = flag_value(flags, "--placement")
                .map(|s| WorktreePlacement::from_str(&s))
                .transpose()?
                .unwrap_or(WorktreePlacement::NewChild);
            let setup_mode = flag_value(flags, "--setup")
                .map(|s| WorktreeSetupMode::from_str(&s))
                .transpose()?
                .unwrap_or(WorktreeSetupMode::Skip);
            let res = worktree_create(
                home,
                &WorktreeCreateRequest {
                    name,
                    repo_dir,
                    managed_root: flag_value(flags, "--root").map(PathBuf::from),
                    branch: flag_value(flags, "--branch"),
                    base_branch: flag_value(flags, "--base-branch"),
                    placement,
                    parent_worktree_id: flag_value(flags, "--parent"),
                    bot_slug: flag_value(flags, "--bot"),
                    setup_mode,
                },
            )?;
            if has_flag(flags, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Created worktree {} ({}) at {} [branch={}, setup_ran={}]",
                    res.worktree.name,
                    res.worktree.id,
                    res.worktree.worktree_path,
                    res.worktree.branch,
                    res.worktree.setup_ran
                );
            }
            Ok(())
        }
        "list" => {
            validate_flags(rest, &["--json"], &["--repo"])?;
            let repo = flag_value(rest, "--repo").map(PathBuf::from);
            let entries = worktree_list(home, repo.as_deref())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "worktrees": entries })).unwrap()
                );
            } else if entries.is_empty() {
                println!("No worktrees found.");
            } else {
                for e in entries {
                    let name = e
                        .managed
                        .as_ref()
                        .map(|m| m.name.as_str())
                        .unwrap_or("(unmanaged)");
                    println!(
                        "{:<18} branch={:<20} dirty={:<5} workers={} {}",
                        name,
                        e.branch.as_deref().unwrap_or("-"),
                        e.dirty,
                        e.live_workers.len(),
                        e.path
                    );
                }
            }
            Ok(())
        }
        "ps" => {
            validate_flags(rest, &["--json"], &["--since", "--repo"])?;
            let since = flag_value(rest, "--since");
            let repo = flag_value(rest, "--repo").map(PathBuf::from);
            let entries = worktree_ps(home, since.as_deref(), repo.as_deref())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "worktrees": entries })).unwrap()
                );
            } else if entries.is_empty() {
                println!("No worktrees found.");
            } else {
                for e in entries {
                    println!(
                        "{:<18} branch={:<18} bot={:<12} state={:<5} dirty={} {}",
                        e.name.as_deref().unwrap_or("(unmanaged)"),
                        e.branch.as_deref().unwrap_or("-"),
                        e.bot_slug.as_deref().unwrap_or("-"),
                        e.sub_agent_state,
                        e.dirty_file_count,
                        e.path
                    );
                }
            }
            Ok(())
        }
        "assign-bot" => {
            validate_flags(rest, &["--json"], &["--worktree", "--bot"])?;
            let wt_sel = flag_value(rest, "--worktree")
                .ok_or_else(|| "usage: jeo-bot worktree assign-bot --worktree <sel> --bot <slug> [--json]".to_string())?;
            let bot = flag_value(rest, "--bot")
                .ok_or_else(|| "worktree assign-bot requires --bot <slug>".to_string())?;
            let wt = worktree_assign_bot(home, &wt_sel, &bot)?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&wt).unwrap());
            } else {
                println!(
                    "Assigned worktree {} ({}) to @{}",
                    wt.id,
                    wt.name,
                    wt.bot_slug.as_deref().unwrap_or("-")
                );
            }
            Ok(())
        }
        "rm" | "remove" => {
            let selector = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .cloned()
                .ok_or_else(|| "usage: jeo-bot worktree rm <id|name> [--force] [--delete-branch] [--archive-hook skip|run] [--json]".to_string())?;
            let flags = &rest[1..];
            validate_flags(
                flags,
                &["--force", "--delete-branch", "--json"],
                &["--archive-hook"],
            )?;
            let run_archive =
                flag_value(flags, "--archive-hook").is_some_and(|v| v.eq_ignore_ascii_case("run"));
            let res = worktree_remove(
                home,
                &selector,
                has_flag(flags, "--force"),
                has_flag(flags, "--delete-branch"),
                run_archive,
            )?;
            if has_flag(flags, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Removed worktree {} ({}) [branch_deleted={}]",
                    res.name, res.id, res.branch_deleted
                );
            }
            Ok(())
        }
        "prune" => {
            validate_flags(rest, &["--json"], &["--repo"])?;
            let repo = flag_value(rest, "--repo").map(PathBuf::from);
            let rep = worktree_prune(home, repo.as_deref())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Pruned stale records={} active_untouched={} git_pruned={}",
                    rep.reconciled_ids.len(),
                    rep.active_untouched,
                    rep.git_pruned
                );
            }
            Ok(())
        }
        other => Err(format!(
            "unknown worktree subcommand '{other}' (expected: create, list, ps, assign-bot, rm, prune)"
        )),
    }
}

pub(crate) fn handle_orch_wave1(home: &BotHome, sub: &str, rest: &[String]) -> Result<(), String> {
    let orch = BotOrchestrator::new(home.clone());
    match sub {
        "run" => {
            let rsub = rest.first().map(String::as_str).unwrap_or("list");
            let rrest = if rest.is_empty() { rest } else { &rest[1..] };
            match rsub {
                "create" => {
                    validate_flags(
                        rrest,
                        &["--json"],
                        &["--objective", "--bot", "--coordinator"],
                    )?;
                    let objective = flag_value(rrest, "--objective")
                        .ok_or_else(|| "orch run create requires --objective <text>".to_string())?;
                    let run = orch
                        .orch_run_create(
                            &objective,
                            flag_value(rrest, "--bot").as_deref(),
                            flag_value(rrest, "--coordinator").as_deref(),
                        )
                        .map_err(|e| e.to_string())?;
                    if has_flag(rrest, "--json") {
                        println!("{}", serde_json::to_string_pretty(&run).unwrap());
                    } else {
                        println!("Created run {} ({})", run.id, run.objective);
                    }
                    Ok(())
                }
                "list" => {
                    validate_flags(rrest, &["--json"], &[])?;
                    let runs = orch.orch_run_list(100).map_err(|e| e.to_string())?;
                    if has_flag(rrest, "--json") {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&json!({ "runs": runs })).unwrap()
                        );
                    } else {
                        for r in runs {
                            println!("{} [{}] {}", r.id, r.status, r.objective);
                        }
                    }
                    Ok(())
                }
                other => Err(format!("unknown orch run subcommand '{other}'")),
            }
        }
        "worker-start" => {
            validate_flags(
                rest,
                &[
                    "--wait",
                    "--force",
                    "--confirm-owner",
                    "--dry-run",
                    "--json",
                ],
                &[
                    "--run",
                    "--task",
                    "--parent",
                    "--bot",
                    "--agent",
                    "--cmd",
                    "--worktree",
                    "--item",
                    "--prompt",
                    "--session",
                    "--space",
                ],
            )?;
            let session_arg = flag_value(rest, "--session");
            let cmd = flag_value(rest, "--cmd")
                .or_else(|| session_arg.as_ref().map(|s| format!("session:{s}")))
                .ok_or_else(|| {
                    "worker-start requires --cmd <shell-command> or --session <session_id>"
                        .to_string()
                })?;
            let bot = flag_value(rest, "--bot").unwrap_or_else(|| "secretary".to_string());
            let wt_arg = flag_value(rest, "--worktree");
            let (wt_id, wt_path) = if let Some(sel) = wt_arg {
                let db = home.open_db().map_err(|e| e.to_string())?;
                if let Ok(Some(m)) = db.get_managed_worktree(&sel) {
                    if m.status != "active" {
                        return Err(format!(
                            "managed worktree '{sel}' is not active (status={})",
                            m.status
                        ));
                    }
                    (Some(m.id), m.worktree_path)
                } else if std::path::Path::new(&sel).is_dir() {
                    (None, sel)
                } else {
                    return Err(format!(
                        "worktree '{sel}' not found and is not an existing directory"
                    ));
                }
            } else {
                (
                    None,
                    std::env::current_dir()
                        .unwrap_or_else(|_| PathBuf::from("."))
                        .to_string_lossy()
                        .to_string(),
                )
            };
            let item_id = flag_value(rest, "--item")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --item '{s}'"))
                })
                .transpose()?;
            let w = orch
                .orch_worker_start(&WorkerStartRequest {
                    run_id: flag_value(rest, "--run"),
                    task_id: flag_value(rest, "--task"),
                    parent_dispatch_id: flag_value(rest, "--parent"),
                    bot_slug: bot,
                    agent: flag_value(rest, "--agent"),
                    command: cmd,
                    worktree_id: wt_id,
                    worktree_path: wt_path,
                    item_id,
                    prompt: flag_value(rest, "--prompt"),
                    wait: has_flag(rest, "--wait"),
                    force_supersede: has_flag(rest, "--force"),
                    session_id: session_arg,
                    space_slug: flag_value(rest, "--space"),
                    confirm_owner: has_flag(rest, "--confirm-owner"),
                    dry_run: has_flag(rest, "--dry-run"),
                    force_spawn_fail_for_test: false,
                })
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&w).unwrap());
            } else {
                println!(
                    "Started worker {} [state={}, liveness={}, depth={}]",
                    w.id, w.state, w.liveness, w.delegation_depth
                );
            }
            Ok(())
        }
        "worker-list" => {
            validate_flags(rest, &["--json"], &["--run"])?;
            let workers = orch
                .orch_worker_list(flag_value(rest, "--run").as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "workers": workers })).unwrap()
                );
            } else if workers.is_empty() {
                println!("No workers recorded.");
            } else {
                for w in workers {
                    println!(
                        "{} state={} liveness={} depth={} bot=@{}",
                        w.id, w.state, w.liveness, w.delegation_depth, w.bot_slug
                    );
                }
            }
            Ok(())
        }
        "worker-status" => {
            let id = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .cloned()
                .ok_or_else(|| {
                    "usage: jeo-bot orch worker-status <dispatch_id> [--json]".to_string()
                })?;
            validate_flags(&rest[1..], &["--json"], &[])?;
            let w = orch.orch_worker_status(&id).map_err(|e| e.to_string())?;
            if has_flag(&rest[1..], "--json") {
                println!("{}", serde_json::to_string_pretty(&w).unwrap());
            } else {
                println!(
                    "{} state={} liveness={} reason={} exit={:?}",
                    w.id,
                    w.state,
                    w.liveness,
                    w.liveness_reason.as_deref().unwrap_or("-"),
                    w.exit_code
                );
            }
            Ok(())
        }
        "worker-stop" => {
            let id = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .cloned()
                .ok_or_else(|| {
                    "usage: jeo-bot orch worker-stop <dispatch_id> [--json]".to_string()
                })?;
            validate_flags(&rest[1..], &["--json"], &[])?;
            let res = orch.orch_worker_stop(&id).map_err(|e| e.to_string())?;
            if has_flag(&rest[1..], "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!(
                    "Stopped worker {} [signal_sent={}, already_exited={}]",
                    res.dispatch.id, res.signal_sent, res.already_exited
                );
            }
            Ok(())
        }
        "send" => {
            validate_flags(
                rest,
                &["--dry-run", "--json"],
                &[
                    "--to",
                    "--from",
                    "--subject",
                    "--body",
                    "--kind",
                    "--priority",
                    "--run",
                    "--task",
                    "--dispatch",
                    "--item",
                    "--thread",
                    "--chat",
                ],
            )?;
            let to =
                flag_value(rest, "--to").ok_or_else(|| "orch send requires --to".to_string())?;
            let subject =
                flag_value(rest, "--subject").unwrap_or_else(|| "(no subject)".to_string());
            let body = flag_value(rest, "--body").unwrap_or_default();
            let kind = flag_value(rest, "--kind")
                .map(|s| AgentMailKind::from_str(&s))
                .transpose()?
                .unwrap_or(AgentMailKind::Status);
            let priority = flag_value(rest, "--priority")
                .map(|s| MailPriority::from_str(&s))
                .transpose()?
                .unwrap_or(MailPriority::Normal);
            let item_id = flag_value(rest, "--item")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --item '{s}'"))
                })
                .transpose()?;
            let payload_json =
                has_flag(rest, "--dry-run").then(|| r#"{"dry_run":true}"#.to_string());
            let mail = orch
                .orch_mail_send(&MailSendRequest {
                    run_id: flag_value(rest, "--run"),
                    task_id: flag_value(rest, "--task"),
                    dispatch_id: flag_value(rest, "--dispatch"),
                    item_id,
                    thread_id: flag_value(rest, "--thread"),
                    reply_to_id: None,
                    from_addr: flag_value(rest, "--from").unwrap_or_else(|| "owner".to_string()),
                    to_addr: to,
                    kind,
                    priority,
                    subject,
                    body,
                    payload_json,
                    chat: flag_value(rest, "--chat"),
                })
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&mail).unwrap());
            } else {
                println!(
                    "Sent mail #{} [{} / {}] -> {}",
                    mail.id, mail.kind, mail.priority, mail.to_addr
                );
            }
            Ok(())
        }
        "reply" => {
            let id_s = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .cloned()
                .ok_or_else(|| "usage: jeo-bot orch reply <mail_id> --body <b> [--from <addr>] [--priority <p>] [--json]".to_string())?;
            let mail_id = id_s
                .parse::<u64>()
                .map_err(|_| format!("invalid mail id '{id_s}'"))?;
            let flags = &rest[1..];
            validate_flags(flags, &["--json"], &["--body", "--from", "--priority"])?;
            let body = flag_value(flags, "--body")
                .ok_or_else(|| "orch reply requires --body".to_string())?;
            let prio = flag_value(flags, "--priority")
                .map(|s| MailPriority::from_str(&s))
                .transpose()?;
            let m = orch
                .orch_mail_reply(
                    mail_id,
                    &flag_value(flags, "--from").unwrap_or_else(|| "owner".to_string()),
                    &body,
                    prio,
                )
                .map_err(|e| e.to_string())?;
            if has_flag(flags, "--json") {
                println!("{}", serde_json::to_string_pretty(&m).unwrap());
            } else {
                println!("Replied with mail #{} to #{}", m.id, mail_id);
            }
            Ok(())
        }
        "mail" => {
            validate_flags(rest, &["--unread", "--json"], &["--run", "--to", "--limit"])?;
            let limit = flag_value(rest, "--limit")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| format!("invalid --limit '{s}'"))
                })
                .transpose()?
                .unwrap_or(50);
            let mail = orch
                .orch_mail_list(
                    flag_value(rest, "--run").as_deref(),
                    flag_value(rest, "--to").as_deref(),
                    has_flag(rest, "--unread"),
                    limit,
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "mail": mail })).unwrap()
                );
            } else if mail.is_empty() {
                println!("No mail.");
            } else {
                for m in mail {
                    println!(
                        "#{} [{} / {}] {} -> {} | {}",
                        m.id, m.priority, m.kind, m.from_addr, m.to_addr, m.subject
                    );
                }
            }
            Ok(())
        }
        other => Err(format!("unknown orch subcommand '{other}'")),
    }
}

/// Parses grouped `--ask <q?> [--option <o>]... [--recommended <1-based>] [--multi]` flags in order.
fn parse_item_set_questions(args: &[String]) -> Result<Vec<ItemQuestionDraft>, String> {
    let mut questions: Vec<ItemQuestionDraft> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--ask" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--ask requires a value".to_string())?;
                questions.push(ItemQuestionDraft {
                    prompt: val.clone(),
                    options: Vec::new(),
                    recommended: None,
                    multi: false,
                });
                i += 2;
            }
            "--option" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--option requires a value".to_string())?;
                let last = questions
                    .last_mut()
                    .ok_or_else(|| "--option must follow --ask".to_string())?;
                last.options.push(val.clone());
                i += 2;
            }
            "--recommended" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "--recommended requires a 1-based integer".to_string())?;
                let idx = val
                    .parse::<u32>()
                    .map_err(|_| format!("invalid --recommended '{val}'"))?;
                let last = questions
                    .last_mut()
                    .ok_or_else(|| "--recommended must follow --ask".to_string())?;
                last.recommended = Some(idx);
                i += 2;
            }
            "--multi" => {
                let last = questions
                    .last_mut()
                    .ok_or_else(|| "--multi must follow --ask".to_string())?;
                last.multi = true;
                i += 1;
            }
            flag if flag.starts_with("--")
                && matches!(
                    flag,
                    "--status"
                        | "--expected-version"
                        | "--comment"
                        | "--waiting-note"
                        | "--actor"
                        | "--reason"
                ) =>
            {
                i += 2;
            }
            "--json" | "--force" => {
                i += 1;
            }
            other => return Err(format!("unknown option '{other}' for item set")),
        }
    }
    Ok(questions)
}

pub(crate) fn handle_item(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "add" => {
            let title = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .cloned()
                .ok_or_else(|| "usage: jeo-bot item add <title> [--bot <slug>] [--status planned|working] [--description <d>] [--done-means <m>] [--assignee <a>] [--json]".to_string())?;
            let flags = &rest[1..];
            validate_flags(
                flags,
                &["--json"],
                &[
                    "--bot",
                    "--status",
                    "--description",
                    "--done-means",
                    "--assignee",
                ],
            )?;
            let status = flag_value(flags, "--status")
                .map(|s| ItemState::from_str(&s))
                .transpose()?
                .unwrap_or(ItemState::Planned);
            let item = orch
                .item_add(
                    &flag_value(flags, "--bot").unwrap_or_else(|| "secretary".to_string()),
                    &title,
                    status,
                    &flag_value(flags, "--description").unwrap_or_default(),
                    &flag_value(flags, "--done-means").unwrap_or_default(),
                    &flag_value(flags, "--assignee").unwrap_or_else(|| "bot".to_string()),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(flags, "--json") {
                println!("{}", serde_json::to_string_pretty(&item).unwrap());
            } else {
                println!(
                    "Created item #{} [{} v{}] {}",
                    item.id, item.status, item.version, item.title
                );
            }
            Ok(())
        }
        "list" => {
            validate_flags(rest, &["--json"], &["--bot", "--status", "--limit"])?;
            let status = flag_value(rest, "--status")
                .map(|s| ItemState::from_str(&s))
                .transpose()?;
            let limit = flag_value(rest, "--limit")
                .map(|s| {
                    s.parse::<usize>()
                        .map_err(|_| format!("invalid --limit '{s}'"))
                })
                .transpose()?
                .unwrap_or(50);
            let (items, counts) = orch
                .item_list(flag_value(rest, "--bot").as_deref(), status, limit)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "items": items, "counts": counts }))
                        .unwrap()
                );
            } else if items.is_empty() {
                println!("No items.");
            } else {
                for it in items {
                    println!(
                        "#{} [{} v{}] @{} {}",
                        it.id, it.status, it.version, it.bot_slug, it.title
                    );
                }
            }
            Ok(())
        }
        "show" => {
            let id = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .ok_or_else(|| "usage: jeo-bot item show <id> [--json]".to_string())?
                .parse::<u64>()
                .map_err(|_| "invalid item id".to_string())?;
            validate_flags(&rest[1..], &["--json"], &[])?;
            let detail = orch.item_show(id).map_err(|e| e.to_string())?;
            if has_flag(&rest[1..], "--json") {
                println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            } else {
                println!(
                    "Item #{} [{} v{}] @{} — {}",
                    detail.item.id,
                    detail.item.status,
                    detail.item.version,
                    detail.item.bot_slug,
                    detail.item.title
                );
                for q in detail.questions.iter().filter(|q| q.status == "open") {
                    println!("  Q#{}: {} (multi={})", q.id, q.prompt, q.multi);
                    for (idx, opt) in q.options.iter().enumerate() {
                        let rec = if q.recommended == Some((idx + 1) as u32) {
                            " [recommended]"
                        } else {
                            ""
                        };
                        println!("    [{}] {opt}{rec}", idx + 1);
                    }
                }
            }
            Ok(())
        }
        "set" => {
            let id = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .ok_or_else(|| "usage: jeo-bot item set <id> [--status <s>] [--expected-version <n>] [--ask <q?> [--option <o>]... [--recommended <n>] [--multi]] [--comment <c>] [--waiting-note <w>] [--json]".to_string())?
                .parse::<u64>()
                .map_err(|_| "invalid item id".to_string())?;
            let flags = &rest[1..];
            let questions = parse_item_set_questions(flags)?;
            let status = flag_value(flags, "--status")
                .map(|s| ItemState::from_str(&s))
                .transpose()?;
            let expected_version = flag_value(flags, "--expected-version")
                .map(|s| {
                    s.parse::<i64>()
                        .map_err(|_| format!("invalid --expected-version '{s}'"))
                })
                .transpose()?;
            let item = orch
                .item_set(&ItemSetRequest {
                    item_id: id,
                    expected_version,
                    status,
                    comment: flag_value(flags, "--comment"),
                    waiting_note: flag_value(flags, "--waiting-note"),
                    force: has_flag(flags, "--force"),
                    reason: flag_value(flags, "--reason"),
                    actor: flag_value(flags, "--actor").unwrap_or_else(|| "owner".to_string()),
                    questions,
                })
                .map_err(|e| e.to_string())?;
            if has_flag(flags, "--json") {
                println!("{}", serde_json::to_string_pretty(&item).unwrap());
            } else {
                println!(
                    "Updated item #{} [{} v{}]",
                    item.id, item.status, item.version
                );
            }
            Ok(())
        }
        "comment" => {
            let id = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .ok_or_else(|| {
                    "usage: jeo-bot item comment <id> <message> [--actor <a>] [--json]".to_string()
                })?
                .parse::<u64>()
                .map_err(|_| "invalid item id".to_string())?;
            let msg = rest
                .get(1)
                .filter(|s| !s.starts_with('-'))
                .cloned()
                .ok_or_else(|| "item comment requires <message>".to_string())?;
            let flags = &rest[2..];
            validate_flags(flags, &["--json"], &["--actor"])?;
            let detail = orch
                .item_comment(
                    id,
                    &flag_value(flags, "--actor").unwrap_or_else(|| "owner".to_string()),
                    &msg,
                )
                .map_err(|e| e.to_string())?;
            if has_flag(flags, "--json") {
                println!("{}", serde_json::to_string_pretty(&detail).unwrap());
            } else {
                println!("Added comment to item #{id}");
            }
            Ok(())
        }
        "link" => {
            let id = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .ok_or_else(|| "usage: jeo-bot item link <id> --kind <dispatch|pr|url|file|automation> --target <t> [--label <l>] [--state open|closed] [--json]".to_string())?
                .parse::<u64>()
                .map_err(|_| "invalid item id".to_string())?;
            let flags = &rest[1..];
            validate_flags(
                flags,
                &["--json"],
                &["--kind", "--target", "--label", "--state", "--actor"],
            )?;
            let kind = flag_value(flags, "--kind")
                .ok_or_else(|| "item link requires --kind".to_string())?;
            let target = flag_value(flags, "--target")
                .ok_or_else(|| "item link requires --target".to_string())?;
            let link = orch
                .item_link(
                    id,
                    &kind,
                    &target,
                    flag_value(flags, "--label").as_deref(),
                    &flag_value(flags, "--state").unwrap_or_else(|| "open".to_string()),
                    &flag_value(flags, "--actor").unwrap_or_else(|| "owner".to_string()),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(flags, "--json") {
                println!("{}", serde_json::to_string_pretty(&link).unwrap());
            } else {
                println!("Linked {}:{} to item #{id}", link.kind, link.target);
            }
            Ok(())
        }
        "answer" => {
            let id = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .ok_or_else(|| "usage: jeo-bot item answer <id> [--question <qid>] [--option <1-based>]... [--text <custom>] [--actor <a>] [--json]".to_string())?
                .parse::<u64>()
                .map_err(|_| "invalid item id".to_string())?;
            let flags = &rest[1..];
            let mut qid: Option<u64> = None;
            let mut opts: Vec<u32> = Vec::new();
            let mut custom_text: Option<String> = None;
            let mut actor = "owner".to_string();
            let mut i = 0;
            while i < flags.len() {
                match flags[i].as_str() {
                    "--question" => {
                        let v = flags.get(i + 1).ok_or("--question requires a value")?;
                        qid = Some(
                            v.parse::<u64>()
                                .map_err(|_| format!("invalid --question '{v}'"))?,
                        );
                        i += 2;
                    }
                    "--option" => {
                        let v = flags
                            .get(i + 1)
                            .ok_or("--option requires a 1-based integer")?;
                        opts.push(
                            v.parse::<u32>()
                                .map_err(|_| format!("invalid --option '{v}'"))?,
                        );
                        i += 2;
                    }
                    "--text" => {
                        custom_text =
                            Some(flags.get(i + 1).ok_or("--text requires a value")?.clone());
                        i += 2;
                    }
                    "--actor" => {
                        actor = flags.get(i + 1).ok_or("--actor requires a value")?.clone();
                        i += 2;
                    }
                    "--json" => i += 1,
                    other => return Err(format!("unknown option '{other}' for item answer")),
                }
            }
            let target_qid = match qid {
                Some(q) => q,
                None => {
                    let detail = orch.item_show(id).map_err(|e| e.to_string())?;
                    detail
                        .questions
                        .iter()
                        .find(|q| q.status == "open")
                        .map(|q| q.id)
                        .ok_or_else(|| format!("no open questions on item #{id}"))?
                }
            };
            let res = orch
                .item_answer(
                    id,
                    &[ItemAnswerInput {
                        question_id: target_qid,
                        selected_options: opts,
                        custom_text,
                    }],
                    &actor,
                )
                .map_err(|e| e.to_string())?;
            if has_flag(flags, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "item": res.item,
                        "all_answered": res.all_answered,
                        "mail_emitted": res.mail_emitted,
                    }))
                    .unwrap()
                );
            } else {
                println!(
                    "Answered item #{} question #{} [status={}, all_answered={}]",
                    id, target_qid, res.item.status, res.all_answered
                );
            }
            Ok(())
        }
        "done" | "cancel" => {
            let target = if sub == "done" {
                ItemState::Done
            } else {
                ItemState::Canceled
            };
            let id = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .ok_or_else(|| format!("usage: jeo-bot item {sub} <id> [--expected-version <n>] [--force] [--reason <r>] [--json]"))?
                .parse::<u64>()
                .map_err(|_| "invalid item id".to_string())?;
            let flags = &rest[1..];
            validate_flags(
                flags,
                &["--force", "--json"],
                &["--expected-version", "--reason", "--actor"],
            )?;
            let expected_version = flag_value(flags, "--expected-version")
                .map(|s| {
                    s.parse::<i64>()
                        .map_err(|_| format!("invalid --expected-version '{s}'"))
                })
                .transpose()?;
            let item = orch
                .item_close(
                    id,
                    target,
                    expected_version,
                    has_flag(flags, "--force"),
                    flag_value(flags, "--reason").as_deref(),
                    &flag_value(flags, "--actor").unwrap_or_else(|| "owner".to_string()),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(flags, "--json") {
                println!("{}", serde_json::to_string_pretty(&item).unwrap());
            } else {
                println!(
                    "Closed item #{} [{} v{}]",
                    item.id, item.status, item.version
                );
            }
            Ok(())
        }
        other => Err(format!("unknown item subcommand '{other}'")),
    }
}

pub(crate) fn handle_automation(orch: &BotOrchestrator, args: &[String]) -> Result<(), String> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { args } else { &args[1..] };
    match sub {
        "create" => {
            validate_flags(
                rest,
                &["--once", "--json"],
                &[
                    "--bot",
                    "--name",
                    "--prompt",
                    "--cron",
                    "--every-ms",
                    "--precheck",
                    "--precheck-timeout",
                    "--on",
                    "--by",
                    "--for",
                    "--item",
                    "--worktree",
                    "--chat-target",
                    "--results-to",
                ],
            )?;
            let bot = flag_value(rest, "--bot").unwrap_or_else(|| "secretary".to_string());
            let name = flag_value(rest, "--name")
                .ok_or_else(|| "automation create requires --name".to_string())?;
            let prompt = flag_value(rest, "--prompt")
                .ok_or_else(|| "automation create requires --prompt".to_string())?;
            let every_ms = flag_value(rest, "--every-ms")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --every-ms '{s}'"))
                })
                .transpose()?;
            let precheck_timeout_secs = flag_value(rest, "--precheck-timeout")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --precheck-timeout '{s}'"))
                })
                .transpose()?;
            let item_id = flag_value(rest, "--item")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --item '{s}'"))
                })
                .transpose()?;
            let rule = orch
                .automation_create(&AutomationCreateRequest {
                    bot_slug: bot,
                    name,
                    prompt,
                    cron_expr: flag_value(rest, "--cron"),
                    every_ms,
                    precheck_cmd: flag_value(rest, "--precheck"),
                    precheck_timeout_secs,
                    on_spec: flag_value(rest, "--on"),
                    once: has_flag(rest, "--once"),
                    by_iso: flag_value(rest, "--by"),
                    for_dur: flag_value(rest, "--for"),
                    item_id,
                    worktree_id: flag_value(rest, "--worktree"),
                    chat_target: flag_value(rest, "--chat-target"),
                    results_to: flag_value(rest, "--results-to"),
                })
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rule).unwrap());
            } else {
                println!(
                    "Created automation {} [{} / {}]",
                    rule.id, rule.kind, rule.status
                );
            }
            Ok(())
        }
        "list" => {
            validate_flags(rest, &["--json"], &["--bot", "--kind"])?;
            let kind = flag_value(rest, "--kind")
                .map(|s| AutomationKind::from_str(&s))
                .transpose()?;
            let list = orch
                .automation_list(flag_value(rest, "--bot").as_deref(), kind)
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "automations": list })).unwrap()
                );
            } else if list.is_empty() {
                println!("No automations configured.");
            } else {
                for a in list {
                    println!(
                        "{} [{} / {}] {} (runs={})",
                        a.id, a.kind, a.status, a.name, a.run_count
                    );
                }
            }
            Ok(())
        }
        "show" => {
            let id = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .ok_or("usage: jeo-bot automation show <id> [--json]")?;
            validate_flags(&rest[1..], &["--json"], &[])?;
            let (rule, runs) = orch.automation_show(id).map_err(|e| e.to_string())?;
            if has_flag(&rest[1..], "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "automation": rule, "runs": runs }))
                        .unwrap()
                );
            } else {
                println!(
                    "{} [{} / {}] {} (runs={})",
                    rule.id, rule.kind, rule.status, rule.name, rule.run_count
                );
            }
            Ok(())
        }
        "pause" => {
            let id = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .ok_or("usage: jeo-bot automation pause <id> [--reason <r>] [--json]")?;
            validate_flags(&rest[1..], &["--json"], &["--reason"])?;
            let rule = orch
                .automation_pause(id, flag_value(&rest[1..], "--reason").as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(&rest[1..], "--json") {
                println!("{}", serde_json::to_string_pretty(&rule).unwrap());
            } else {
                println!("Paused automation {}", rule.id);
            }
            Ok(())
        }
        "resume" => {
            let id = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .ok_or("usage: jeo-bot automation resume <id> [--json]")?;
            validate_flags(&rest[1..], &["--json"], &[])?;
            let rule = orch.automation_resume(id).map_err(|e| e.to_string())?;
            if has_flag(&rest[1..], "--json") {
                println!("{}", serde_json::to_string_pretty(&rule).unwrap());
            } else {
                println!("Resumed automation {}", rule.id);
            }
            Ok(())
        }
        "remove" | "rm" => {
            let id = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .ok_or("usage: jeo-bot automation remove <id> [--json]")?;
            validate_flags(&rest[1..], &["--json"], &[])?;
            let removed = orch.automation_remove(id).map_err(|e| e.to_string())?;
            if has_flag(&rest[1..], "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({ "removed": removed })).unwrap()
                );
            } else {
                println!("Removed automation {id}: {removed}");
            }
            Ok(())
        }
        "trigger-options" => {
            validate_flags(rest, &["--json"], &["--bot"])?;
            let bot = flag_value(rest, "--bot");
            let report = orch
                .automation_trigger_options_for_bot(bot.as_deref())
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&report).unwrap());
            } else {
                println!("Available ({}):", report.available.len());
                for o in report.available {
                    println!(
                        "  {}.{} owner={} — {}",
                        o.source, o.event, o.supports_owner_events, o.description
                    );
                }
                if !report.unavailable.is_empty() {
                    println!("Unavailable ({}):", report.unavailable.len());
                    for o in report.unavailable {
                        println!(
                            "  {}.{} [{}]",
                            o.source,
                            o.event,
                            o.reason.as_deref().unwrap_or("unavailable")
                        );
                    }
                }
            }
            Ok(())
        }
        "watch-pr" => {
            let pr_ref = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .ok_or("usage: jeo-bot automation watch-pr <owner/repo#n> --bot <slug> [--for <dur>] [--by <iso>] [--item <n>] [--prompt <p>] [--json]")?;
            let flags = &rest[1..];
            validate_flags(
                flags,
                &["--json"],
                &["--bot", "--for", "--by", "--item", "--prompt"],
            )?;
            let item_id = flag_value(flags, "--item")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --item '{s}'"))
                })
                .transpose()?;
            let rule = orch
                .automation_watch_pr(
                    &flag_value(flags, "--bot").unwrap_or_else(|| "secretary".to_string()),
                    pr_ref,
                    flag_value(flags, "--for").as_deref(),
                    flag_value(flags, "--by").as_deref(),
                    item_id,
                    flag_value(flags, "--prompt").as_deref(),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(flags, "--json") {
                println!("{}", serde_json::to_string_pretty(&rule).unwrap());
            } else {
                println!(
                    "Watching PR {} via automation {} (deadline={})",
                    pr_ref,
                    rule.id,
                    rule.deadline_at.as_deref().unwrap_or("-")
                );
            }
            Ok(())
        }
        "watch-workflow" => {
            let run_url = rest
                .first()
                .filter(|s| !s.starts_with('-'))
                .ok_or("usage: jeo-bot automation watch-workflow <run-url> --bot <slug> [--repo-id <id>] [--contains <s>] [--by <iso>] [--item <n>] [--prompt <p>] [--json]")?;
            let flags = &rest[1..];
            validate_flags(
                flags,
                &["--json"],
                &[
                    "--bot",
                    "--repo-id",
                    "--contains",
                    "--by",
                    "--item",
                    "--prompt",
                ],
            )?;
            let item_id = flag_value(flags, "--item")
                .map(|s| {
                    s.parse::<u64>()
                        .map_err(|_| format!("invalid --item '{s}'"))
                })
                .transpose()?;
            let rule = orch
                .automation_watch_workflow(
                    &flag_value(flags, "--bot").unwrap_or_else(|| "secretary".to_string()),
                    run_url,
                    flag_value(flags, "--repo-id").as_deref(),
                    flag_value(flags, "--contains").as_deref(),
                    flag_value(flags, "--by").as_deref(),
                    item_id,
                    flag_value(flags, "--prompt").as_deref(),
                )
                .map_err(|e| e.to_string())?;
            if has_flag(flags, "--json") {
                println!("{}", serde_json::to_string_pretty(&rule).unwrap());
            } else {
                println!("Watching workflow {} via automation {}", run_url, rule.id);
            }
            Ok(())
        }
        "tick" => {
            validate_flags(rest, &["--dry-run", "--json"], &[])?;
            let rep = orch
                .automation_tick(
                    &AskOptions {
                        dry_run: has_flag(rest, "--dry-run"),
                        ..Default::default()
                    },
                    None,
                )
                .map_err(|e| e.to_string())?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap());
            } else {
                println!(
                    "Automation tick: evaluated={} fired={} skipped_precheck={} expired={} failed={}",
                    rep.evaluated, rep.fired, rep.skipped_precheck, rep.expired, rep.failed
                );
            }
            Ok(())
        }
        other => Err(format!("unknown automation subcommand '{other}'")),
    }
}
