//! REST side of the team: settings, starter bots, "Try it", runs and the owner's answers. Also
//! the `team` block of the live payload and the profile fields of the bot editor.

use super::{
    bot_folders, build_bot_summary, contains_active_token, is_safe_path_id, make_orch,
    map_bots_error, parse_json_object, parse_optional_opt_string_field,
    parse_optional_string_list_field, redact_workspace_display, sanitize_and_redact_text,
    scrub_ui_text_with_workspaces, write_ui_json_scrub, UiServerState, UiStream,
};
use jeo_bot_bots::{
    BotOrchestrator, BotsError, ChatOutcome, EditBotParams, StartRunParams, TeamWorkerOverview,
};
use jeo_bot_store::{BotHome, StateDb, StoreError};
use jeo_bot_types::{
    team_templates, AccessMode, BotConfig, DelegationOrigin, DelegationRun, ItemAction,
    JevRuntimeMode, RequestLang, TeamConfigFile,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::Ordering;

/// Newest runs in `GET /api/ui/team`. Open runs are always in the list, however old they are.
const TEAM_PAGE_RUNS: usize = 20;
/// Newest runs in the live payload that every open tab receives, besides the open ones.
const TEAM_LIVE_RUNS: usize = 5;
/// Longest text kept per field in lists of runs. `GET .../runs/<id>` returns everything.
const LISTED_TEXT_CHARS: usize = 2_000;
const RUNS_PREFIX: &str = "/api/ui/team/runs/";

type HttpError = (u16, &'static str, String);

fn bad_request(msg: impl Into<String>) -> HttpError {
    (400, "Bad Request", msg.into())
}

/// A team route that changes something or asks for a computation: POST only, with CSRF token.
pub(crate) fn is_post_route(path: &str) -> bool {
    matches!(
        path,
        "/api/ui/team/config"
            | "/api/ui/team/templates"
            | "/api/ui/team/route-preview"
            | "/api/ui/team/run"
    ) || path.strip_prefix(RUNS_PREFIX).is_some_and(|rest| {
        ["/approve", "/cancel", "/resolve", "/worker"]
            .iter()
            .any(|action| rest.ends_with(action))
    })
}

/// A team or bot-editor route that only reads.
pub(crate) fn is_get_route(path: &str) -> bool {
    let single = |prefix: &str| {
        path.strip_prefix(prefix)
            .is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
    };
    path == "/api/ui/team" || single(RUNS_PREFIX) || single("/api/ui/bots/")
}

pub(crate) fn is_team_path(path: &str) -> bool {
    path == "/api/ui/team" || path.starts_with("/api/ui/team/")
}

/// Answer a request below `/api/ui/team`. Method, sign-in and CSRF were checked before.
pub(crate) fn handle(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    path: &str,
    body: &[u8],
    server_token: &str,
) -> Result<(), std::io::Error> {
    let orch = make_orch(home, ui_state);
    let request = Request {
        orch: &orch,
        ui_state,
        body,
        server_token,
    };
    let answer = match path {
        "/api/ui/team" => request.page(),
        "/api/ui/team/config" => request.save_config(),
        "/api/ui/team/templates" => request.install_templates(),
        "/api/ui/team/route-preview" => request.preview(),
        "/api/ui/team/run" => request.start_run(),
        _ => match path.strip_prefix(RUNS_PREFIX) {
            Some(rest) => request.run_route(rest),
            None => Err((404, "Not Found", "not_found".to_string())),
        },
    };
    let (status, reason, payload) = match answer {
        Ok((status, reason, payload)) => (status, reason, payload),
        Err((status, reason, msg)) => (status, reason, json!({ "error": msg })),
    };
    write_ui_json_scrub(stream, status, reason, &payload, &[], Some(server_token))
}

struct Request<'a> {
    orch: &'a BotOrchestrator,
    ui_state: &'a UiServerState,
    body: &'a [u8],
    server_token: &'a str,
}

type Answer = Result<(u16, &'static str, Value), HttpError>;

fn ok(payload: Value) -> Answer {
    Ok((200, "OK", payload))
}

impl Request<'_> {
    fn members(&self) -> Result<Vec<TeamWorkerOverview>, HttpError> {
        let dry_run = self.ui_state.dry_run;
        let rows = self.orch.team_worker_overview_for(dry_run);
        rows.map_err(map_bots_error)
    }

    fn page(&self) -> Answer {
        let config = self.orch.team_config().map_err(map_bots_error)?;
        let workers = self.members()?;
        let runs = self
            .orch
            .home
            .open_db()
            .and_then(|db| newest_and_open(&db, TEAM_PAGE_RUNS))
            .map_err(|e| map_bots_error(BotsError::Store(e)))?;
        let bots = self.orch.list_bots().unwrap_or_default();
        ok(json!({
            "config": config,
            "workers": workers,
            "templates": team_templates(),
            // Bots that cannot change files where they work now, whatever their access is, and why.
            "no_coding_folder": bots
                .iter()
                .filter_map(|b| {
                    let gap = bot_folders::coding_folder_gap(&self.orch.home, b)?;
                    Some((b.slug.clone(), json!(gap)))
                })
                .collect::<Map<String, Value>>(),
            "runs": listed_runs(&runs, &bots),
            "executor_live": self.ui_state.executor.is_some(),
            "dry_run": self.ui_state.dry_run,
            "jev": self.orch.team_jev_status().map_err(map_bots_error)?,
            // The switch on the Providers page, which does not count for the team.
            "jev_elsewhere_off": self
                .orch
                .load_jev_config()
                .is_ok_and(|cfg| cfg.mode == JevRuntimeMode::Off),
            "route_report": self.orch.team_route_report().map_err(map_bots_error)?,
        }))
    }

    fn save_config(&self) -> Answer {
        let obj = self.json_body()?;
        let config = self.config_field(&obj)?.ok_or_else(|| {
            bad_request("the request needs a 'config' object with the team settings")
        })?;
        let expected = match obj.get("expected_updated_at") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(s.as_str()),
            Some(_) => return Err(bad_request("invalid_expected_updated_at_field_type")),
        };
        match self.orch.save_team_config_and_clean(config, expected) {
            Ok((config, removed)) => {
                self.changed();
                ok(json!({ "config": config, "removed": removed }))
            }
            // The newer settings come along, so the page can put the owner's edits on top.
            Err(BotsError::Store(StoreError::Conflict(msg))) => Ok((
                409,
                "Conflict",
                json!({ "error": msg, "config": self.orch.team_config().ok() }),
            )),
            Err(e) => Err(map_bots_error(e)),
        }
    }

    fn install_templates(&self) -> Answer {
        let obj = self.json_body()?;
        let ids = parse_optional_string_list_field(&obj, "ids", self.server_token)
            .map_err(bad_request)?;
        let lang = match parse_optional_opt_string_field(&obj, "lang", self.server_token)
            .map_err(bad_request)?
            .flatten()
            .as_deref()
        {
            None | Some("en") => RequestLang::Other,
            Some("ko") => RequestLang::Ko,
            Some(_) => return Err(bad_request("lang must be en or ko")),
        };
        let config = self
            .orch
            .install_team_templates_in(&ids.unwrap_or_default(), lang)
            .map_err(map_bots_error)?;
        self.ui_state
            .bot_state_version
            .fetch_add(1, Ordering::SeqCst);
        self.changed();
        let workers = self.members()?;
        ok(json!({ "config": config, "workers": workers }))
    }

    fn preview(&self) -> Answer {
        let obj = self.json_body()?;
        let config = self.config_field(&obj)?;
        let got = self
            .orch
            .preview_team_route_for(
                &self.text_field(&obj, "text")?,
                config,
                self.ui_state.dry_run,
            )
            .map_err(map_bots_error)?;
        ok(json!({ "route": got.route, "gate": got.gate }))
    }

    fn start_run(&self) -> Answer {
        let obj = self.json_body()?;
        let session_id = parse_optional_opt_string_field(&obj, "session_id", self.server_token)
            .map_err(bad_request)?
            .flatten();
        let dry_run = super::parse_optional_bool_field(&obj, "dry_run", false)
            .map_err(bad_request)?
            || self.ui_state.dry_run;
        let run = self
            .orch
            .start_team_run(StartRunParams {
                request: self.text_field(&obj, "request")?,
                session_id,
                origin: DelegationOrigin::Web,
                dry_run,
                mock_replies: BTreeMap::new(),
                gate: None,
            })
            .map_err(map_bots_error)?;
        self.changed();
        let run = self.full_run(&run);
        Ok((202, "Accepted", json!({ "run": run })))
    }

    /// `<id>`, `<id>/approve|cancel` or `<id>/items/<n>/resolve|worker`.
    fn run_route(&self, rest: &str) -> Answer {
        let not_found = || (404, "Not Found", "not_found".to_string());
        let parts: Vec<&str> = rest.split('/').collect();
        let id = parts[0];
        if !is_safe_path_id(id) || contains_active_token(id, self.server_token) {
            return Err(bad_request("invalid_run_id"));
        }
        let run = match parts[1..] {
            [] => self.orch.show_team_run(id),
            ["approve"] => self.orch.approve_team_run(id),
            ["cancel"] => {
                let obj = self.json_body()?;
                let reason = parse_optional_opt_string_field(&obj, "reason", self.server_token)
                    .map_err(bad_request)?
                    .flatten();
                self.orch.cancel_team_run(id, reason.as_deref())
            }
            ["items", n, action @ ("resolve" | "worker")] => {
                let ordinal: u32 = n
                    .parse()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| bad_request("invalid_item_number"))?;
                let obj = self.json_body()?;
                let field = |name: &str| {
                    obj.get(name)
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && !contains_active_token(s, self.server_token))
                        .ok_or_else(|| bad_request(format!("the request needs '{name}'")))
                };
                if action == "resolve" {
                    let action = ItemAction::parse(field("action")?).map_err(bad_request)?;
                    self.orch.resolve_team_item(id, ordinal, action)
                } else {
                    self.orch.label_team_item(id, ordinal, field("slug")?)
                }
            }
            _ => return Err(not_found()),
        }
        .map_err(map_bots_error)?;
        if parts.len() > 1 {
            self.changed();
        }
        ok(json!({ "run": self.full_run(&run) }))
    }

    fn json_body(&self) -> Result<Value, HttpError> {
        parse_json_object(self.body).map_err(|()| bad_request("invalid_json_body"))
    }

    fn text_field(&self, obj: &Value, name: &str) -> Result<String, HttpError> {
        let raw = obj.get(name).and_then(Value::as_str).unwrap_or("");
        let text = sanitize_and_redact_text(raw, Some(self.server_token));
        let text = text.trim();
        if text.is_empty() {
            return Err(bad_request(format!("{name}_cannot_be_empty")));
        }
        Ok(text.to_string())
    }

    fn config_field(&self, obj: &Value) -> Result<Option<TeamConfigFile>, HttpError> {
        let Some(raw) = obj.get("config").filter(|v| !v.is_null()) else {
            return Ok(None);
        };
        if contains_active_token(&raw.to_string(), self.server_token) {
            return Err(bad_request("active_ui_token_not_allowed"));
        }
        if !raw.is_object() {
            return Err(bad_request("'config' must be an object"));
        }
        serde_json::from_value(raw.clone())
            .map(Some)
            .map_err(|e| bad_request(format!("these team settings cannot be read: {e}")))
    }

    fn full_run(&self, run: &DelegationRun) -> Value {
        let paths = private_paths(&self.orch.list_bots().unwrap_or_default());
        run_json(run, &paths, RunTexts::Whole)
    }

    /// Tell every open tab to reload the team.
    fn changed(&self) {
        self.ui_state
            .orch_state_version
            .fetch_add(1, Ordering::SeqCst);
    }
}

/// Folders of the owner's bots, which must not reach the browser in full.
fn private_paths(bots: &[BotConfig]) -> Vec<String> {
    bots.iter()
        .flat_map(|b| [Some(b.workspace.clone()), b.coding_workspace.clone()])
        .flatten()
        .filter(|p| !p.trim().is_empty())
        .collect()
}

/// The newest runs, and every run that is still open: one that waits for the owner must not
/// disappear behind newer ones.
fn newest_and_open(db: &StateDb, newest: usize) -> Result<Vec<DelegationRun>, StoreError> {
    let mut runs = db.list_delegations(newest)?;
    let mut open = db.list_active_delegations()?;
    open.retain(|run| runs.iter().all(|shown| shown.id != run.id));
    open.reverse();
    runs.extend(open);
    Ok(runs)
}

fn listed_runs(runs: &[DelegationRun], bots: &[BotConfig]) -> Vec<Value> {
    let paths = private_paths(bots);
    runs.iter()
        .map(|run| run_json(run, &paths, RunTexts::Short))
        .collect()
}

/// The runs of one page of a conversation. There the answer of the team is a message, so it is
/// whole.
pub(crate) fn runs_of_conversation(home: &BotHome, runs: &[DelegationRun]) -> Vec<Value> {
    if runs.is_empty() {
        return Vec::new();
    }
    let paths = private_paths(&home.list_bots().unwrap_or_default());
    runs.iter()
        .map(|run| run_json(run, &paths, RunTexts::ShortParts))
        .collect()
}

/// Which texts of a run are shortened to `LISTED_TEXT_CHARS`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RunTexts {
    /// None, and the settings snapshot comes along.
    Whole,
    /// Those of its parts.
    ShortParts,
    /// All.
    Short,
}

/// A run for the browser. `"cut": true` says that a text was shortened.
fn run_json(run: &DelegationRun, paths: &[String], texts: RunTexts) -> Value {
    let mut cut = false;
    let mut tidy = |text: &mut String, shorten: bool| {
        let clean = scrub_ui_text_with_workspaces(text, paths);
        *text = if shorten && clean.chars().count() > LISTED_TEXT_CHARS {
            cut = true;
            clean.chars().take(LISTED_TEXT_CHARS).collect()
        } else {
            clean
        };
    };
    let short_run = texts == RunTexts::Short;
    let short_parts = texts != RunTexts::Whole;
    let mut run = run.clone();
    tidy(&mut run.request, short_run);
    for text in [&mut run.result, &mut run.error].into_iter().flatten() {
        tidy(text, short_run);
    }
    for item in &mut run.items {
        tidy(&mut item.prompt, short_parts);
        for text in [&mut item.result, &mut item.error].into_iter().flatten() {
            tidy(text, short_parts);
        }
    }
    let mut value = json!(run);
    if let (Some(obj), true) = (value.as_object_mut(), short_parts) {
        obj.remove("config");
        obj.insert("cut".to_string(), json!(cut));
    }
    value
}

/// The `team` block of the live payload.
pub(crate) fn live_block(home: &BotHome, db: &StateDb) -> Value {
    let config = home.load_team_config().ok().flatten().unwrap_or_default();
    let runs = newest_and_open(db, TEAM_LIVE_RUNS).unwrap_or_default();
    let bots = home.list_bots().unwrap_or_default();
    json!({
        "enabled": config.enabled,
        "host_slug": config.host_slug,
        "auto_delegate": config.auto_delegate,
        "updated_at": config.updated_at,
        "active_runs": db.list_active_delegation_ids().map_or(0, |ids| ids.len()),
        "waiting_runs": db.list_delegations_waiting_for_owner().map_or(0, |ids| ids.len()),
        "led_runs": db.count_delegations_by_host().unwrap_or_default(),
        "runs": listed_runs(&runs, &bots),
    })
}

/// The answer to a chat message: 201 `{task}`, or 202 `{run}` when the team took it.
pub(crate) fn chat_outcome_json(
    home: &BotHome,
    outcome: &ChatOutcome,
) -> (u16, &'static str, Map<String, Value>) {
    let mut payload = Map::new();
    match outcome {
        ChatOutcome::Task { task, notice } => {
            payload.insert(
                "task".to_string(),
                super::sanitize_task_for_ui_with_home(home, task),
            );
            if let Some(notice) = notice {
                payload.insert("notice".to_string(), json!(notice));
            }
            (201, "Created", payload)
        }
        ChatOutcome::Run(run) => {
            let paths = private_paths(&home.list_bots().unwrap_or_default());
            let run = run_json(run, &paths, RunTexts::Whole);
            payload.insert("run".to_string(), run);
            (202, "Accepted", payload)
        }
    }
}

/// `GET /api/ui/bots/<slug>`: what the bot editor shows besides the usual summary.
pub(crate) fn handle_bot_detail(
    home: &BotHome,
    stream: &UiStream,
    ui_state: &UiServerState,
    slug: &str,
    is_owner: bool,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let answer = bot_detail(home, ui_state, slug, is_owner, server_token);
    let (status, reason, payload) = match answer {
        Ok(payload) => (200, "OK", payload),
        Err((status, reason, msg)) => (status, reason, json!({ "error": msg })),
    };
    write_ui_json_scrub(stream, status, reason, &payload, &[], Some(server_token))
}

fn bot_detail(
    home: &BotHome,
    ui_state: &UiServerState,
    slug: &str,
    is_owner: bool,
    server_token: &str,
) -> Result<Value, HttpError> {
    if jeo_bot_policy::validate_bot_slug(slug).is_err() {
        return Err(bad_request("invalid_bot_slug"));
    }
    let bot = home
        .load_bot(slug)
        .map_err(|e| map_bots_error(BotsError::Store(e)))?;
    let soul = home.read_soul(slug).unwrap_or_default();
    // A text the display filter changes must not be saved back, or the owner would lose it.
    let survives = |text: &str| sanitize_and_redact_text(text, Some(server_token)) == text;
    let profiles = ui_state
        .bot_profiles
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let resets = ui_state
        .bot_reset_after
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let router = home.load_router_config().ok().flatten();
    let skill_dirs: Vec<PathBuf> = bot
        .skills_dirs
        .iter()
        .flatten()
        .map(PathBuf::from)
        .collect();
    let skills_known: Vec<String> = home
        .list_skill_documents(slug, &skill_dirs)
        .unwrap_or_default()
        .into_iter()
        .map(|doc| doc.name)
        .collect();
    let summary = build_bot_summary(home, &bot, router.as_ref(), 0, &profiles, &resets);
    Ok(json!({
        "bot": summary,
        "soul": soul,
        "soul_editable": survives(&soul),
        "tools_allow": bot.tools_allow,
        "tools_known": jeo_bot_policy::READONLY_BOT_TOOLS,
        "skills_allow": bot.skills_allow,
        "skills_known": skills_known,
        "skills_dirs": bot
            .skills_dirs
            .as_ref()
            .map(|dirs| dirs.iter().map(|d| redact_workspace_display(d)).collect::<Vec<_>>()),
        "allow_mcp_in_readonly": bot.allow_mcp_in_readonly,
        "folders": bot_folders::for_editor(home, &bot, is_owner),
    }))
}

/// The profile fields of `POST /api/ui/bots/<slug>/config`. A field that is absent stays as it
/// is; `null` clears an avatar and lets the lists follow the defaults again.
pub(crate) fn parse_bot_profile(
    obj: &Value,
    existing: &BotConfig,
    server_token: &str,
) -> Result<EditBotParams, HttpError> {
    let text = |field: &str| parse_optional_opt_string_field(obj, field, server_token);
    let mut edit = EditBotParams {
        name: match text("name").map_err(bad_request)? {
            Some(None) => return Err(bad_request("a bot needs a name")),
            other => other.flatten(),
        },
        description: text("description")
            .map_err(bad_request)?
            .map(Option::unwrap_or_default),
        avatar: text("avatar").map_err(bad_request)?,
        ..EditBotParams::default()
    };
    if let Some(raw) = text("access_mode").map_err(bad_request)? {
        let wanted = AccessMode::from_str(&raw.unwrap_or_default()).map_err(bad_request)?;
        if wanted == AccessMode::Full && existing.access_mode != AccessMode::Full {
            return Err((
                403,
                "Forbidden",
                "full access can only be given on the command line: jbs edit <slug> --access full"
                    .to_string(),
            ));
        }
        edit.access_mode = Some(wanted);
    }
    match obj.get("soul") {
        None => {}
        // Line breaks and spaces are part of the text, so it is not trimmed.
        Some(Value::String(soul)) => {
            if contains_active_token(soul, server_token) {
                return Err(bad_request("active_ui_token_not_allowed"));
            }
            edit.soul = Some(soul.clone());
        }
        Some(_) => return Err(bad_request("invalid_soul_field_type")),
    }
    let list = |field: &str| -> Result<(Option<Vec<String>>, bool), HttpError> {
        if obj.get(field).is_some_and(Value::is_null) {
            return Ok((None, true));
        }
        let list = parse_optional_string_list_field(obj, field, server_token);
        Ok((list.map_err(bad_request)?, false))
    };
    (edit.tools_allow, edit.clear_tools_allow) = list("tools_allow")?;
    (edit.skills_allow, edit.clear_skills_allow) = list("skills_allow")?;
    match obj.get("skills_dirs") {
        None => {}
        Some(Value::Null) => edit.clear_skills_dirs = true,
        Some(_) => return Err((
            403,
            "Forbidden",
            "skill folders can only be set on the command line: jbs edit <slug> --skills-dir <dir>"
                .to_string(),
        )),
    }
    if obj.get("allow_mcp_in_readonly").is_some() {
        edit.allow_mcp_in_readonly = Some(
            super::parse_optional_bool_field(obj, "allow_mcp_in_readonly", false)
                .map_err(bad_request)?,
        );
    }
    Ok(edit)
}
