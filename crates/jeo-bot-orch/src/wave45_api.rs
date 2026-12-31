//! Authenticated Wave 4.5A REST endpoints for Web UI (`/api/ui/*`) and `/v1/*`:
//! - D1: `GET /api/ui/approvals`, `POST /api/ui/approvals/decide`, `POST /api/ui/safety/screen`
//! - D2: `GET /api/ui/security/posture`
//! - D3: `POST /api/ui/credentials/capture`, `GET /api/ui/vault/status`, `POST /api/ui/vault/revoke` (`Cache-Control: no-store`, zero secret echo!)
//! - D4: `GET /api/ui/activity`, `GET /api/ui/upcoming`, `GET/POST /api/ui/spaces`, `POST /api/ui/spaces/:slug/update`, `GET/POST /api/ui/goals`, `POST /api/ui/goals/:slug/sync`
//! - D5: `GET /api/ui/browser/status`, `GET/POST /api/ui/browser/profiles`, `POST /api/ui/browser/snapshot`

use jeo_bot_bots::{
    AskOptions, BotOrchestrator, BrowserSnapshotRequest, CreateBotParams, EditBotParams,
    SpaceCreateRequest, SpaceUpdateRequest, VaultCaptureRequest,
};
use jeo_bot_kg::KgDb;
use jeo_bot_mcp::server::{
    load_mcp_server_allow_writes, mcp_server_config_path, mcp_server_tool_definitions,
};
use jeo_bot_policy::slack_cards::validate_slack_card;
use jeo_bot_policy::RATTLE_UPSTREAM_COMMIT;
use jeo_bot_store::{write_private_file, BotHome};
use jeo_bot_types::{
    AccessMode, AgentRole, ApprovalDecisionStatus, ApprovalScope, CliAgentKind, CostTier,
    OutboxStatus, RouterProfile, RoutingStrategy, SafetySource, SandboxEgressPolicy, SandboxMode,
    ThinkingLevel,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::atomic::Ordering;

pub(crate) struct Wave45RuntimeCtx<'a> {
    pub(crate) ui_state: Option<&'a crate::ui::UiServerState>,
    pub(crate) active_proxy_conns: usize,
    pub(crate) active_sse_conns: usize,
    pub(crate) dry_run: bool,
    pub(crate) clear_cookie: bool,
}

const BOT_TEMPLATES: &[(&str, &str)] = &[
    ("secretary", "Executive Secretary"),
    ("coding-reviewer", "Coding Reviewer"),
    ("release-ops", "Release Ops"),
    ("research-analyst", "Research Analyst"),
    ("triage-assistant", "Triage Assistant"),
    ("incident-commander", "Incident Commander"),
    ("security-auditor", "Security Auditor"),
    ("architecture-critic", "Architecture Critic"),
    ("docs-librarian", "Docs Librarian"),
    ("qa-verifier", "QA Verifier"),
    ("ci-steward", "CI Steward"),
    ("pr-shepherd", "PR Shepherd"),
    ("data-analyst", "Data Analyst"),
    ("product-spec", "Product Specifier"),
    ("design-reviewer", "Design Reviewer"),
    ("sql-guardian", "SQL Guardian"),
    ("rust-specialist", "Rust Specialist"),
    ("frontend-craft", "Frontend Craft"),
    ("api-steward", "API Steward"),
    ("dep-curator", "Dependency Curator"),
    ("perf-profiler", "Perf Profiler"),
    ("support-desk", "Support Desk"),
    ("meeting-scribe", "Meeting Scribe"),
    ("knowledge-curator", "Knowledge Curator"),
];

fn strip_prefix_norm(path: &str) -> Option<&str> {
    path.strip_prefix("/v1")
        .or_else(|| path.strip_prefix("/api/ui"))
}

fn match_space_update_slug(rest: &str) -> Option<&str> {
    rest.strip_prefix("/spaces/")
        .and_then(|s| s.strip_suffix("/update"))
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('/'))
}

fn match_goal_sync_slug(rest: &str) -> Option<&str> {
    rest.strip_prefix("/goals/")
        .and_then(|s| s.strip_suffix("/sync"))
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('/'))
}

fn match_visual_file_param(rest: &str) -> Option<&str> {
    let f = rest.strip_prefix("/visuals/")?;
    if f.is_empty() || f.contains('/') || matches!(f, "render" | "save") {
        return None;
    }
    Some(f)
}

pub(crate) fn is_wave45_no_store_route(path: &str) -> bool {
    let Some(rest) = strip_prefix_norm(path) else {
        return false;
    };
    matches!(
        rest,
        "/credentials/capture" | "/vault/status" | "/vault/revoke"
    )
}

pub(crate) fn is_wave45_route(path: &str) -> bool {
    let Some(rest) = strip_prefix_norm(path) else {
        return false;
    };
    match_space_update_slug(rest).is_some()
        || match_goal_sync_slug(rest).is_some()
        || match_visual_file_param(rest).is_some()
        || matches!(
            rest,
            "/approvals"
                | "/approvals/decide"
                | "/approvals/revoke"
                | "/safety/screen"
                | "/safety/clear-taint"
                | "/security/posture"
                | "/security/rattle"
                | "/credentials/capture"
                | "/vault/status"
                | "/vault/revoke"
                | "/activity"
                | "/activity/reset-latch"
                | "/upcoming"
                | "/spaces"
                | "/goals"
                | "/browser/status"
                | "/browser/profiles"
                | "/browser/snapshot"
                | "/bots/config"
                | "/rooms"
                | "/rooms/create"
                | "/rooms/members"
                | "/rooms/post"
                | "/rooms/stop"
                | "/router/config"
                | "/proxy/status"
                | "/mcp/server"
                | "/connectors/outbox"
                | "/memory/md"
                | "/memory/search"
                | "/home-chats"
                | "/home-chats/new"
                | "/kg/search"
                | "/slack-cards/validate"
                | "/cloud/status"
                | "/cloud/logout-all"
        )
}

pub(crate) fn is_wave45_post_route(path: &str) -> bool {
    let Some(rest) = strip_prefix_norm(path) else {
        return false;
    };
    match_space_update_slug(rest).is_some()
        || match_goal_sync_slug(rest).is_some()
        || matches!(
            rest,
            "/approvals/decide"
                | "/approvals/revoke"
                | "/safety/screen"
                | "/safety/clear-taint"
                | "/credentials/capture"
                | "/vault/revoke"
                | "/activity/reset-latch"
                | "/spaces"
                | "/goals"
                | "/browser/profiles"
                | "/browser/snapshot"
                | "/bots/config"
                | "/rooms/create"
                | "/rooms/members"
                | "/rooms/post"
                | "/rooms/stop"
                | "/router/config"
                | "/mcp/server"
                | "/home-chats/new"
                | "/slack-cards/validate"
                | "/cloud/logout-all"
        )
}

type ApiResp = (u16, &'static str, Value);

fn parse_json(body: &[u8]) -> Result<Value, ApiResp> {
    if body.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_slice::<Value>(body)
        .ok()
        .filter(Value::is_object)
        .ok_or_else(|| (400, "Bad Request", json!({ "error": "invalid_json_body" })))
}

fn s_opt<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn rattle_fsms_manifest() -> Value {
    json!([
        {
            "name": "policy_gate",
            "crate_path": "rattle/crates/policy_gate",
            "rust_mirror": "crates/jeo-bot-policy/src/policy_gate.rs",
            "states": 3,
            "state_names": ["Allow", "RequireConfirm", "Deny"],
            "invariant": "READONLY_TOOL_COUNT=5, SKILL_TOON_MAX_BYTES=1536, MAX_ROUTER_FALLBACK_HOPS=5, MAX_PROXY_TOOLS=64"
        },
        {
            "name": "room_fsm",
            "crate_path": "rattle/crates/room_fsm",
            "rust_mirror": "crates/jeo-bot-policy/src/room_fsm.rs",
            "states": 7,
            "state_names": ["Queued", "Running", "Done", "Quiet", "Capped", "CancelledByStop", "DeadMail"],
            "invariant": "max_hops <= 20, max_turns <= 64, monotonic stopped_through_seq fence"
        },
        {
            "name": "env_filter",
            "crate_path": "rattle/crates/env_filter",
            "rust_mirror": "crates/jeo-bot-policy/src/env_filter.rs",
            "states": 2,
            "state_names": ["Scrubbed", "Rejected"],
            "invariant": "Strips LD_*, DYLD_*, credentials, and host secrets before child spawn"
        },
        {
            "name": "scheduler_fsm",
            "crate_path": "rattle/crates/scheduler_fsm",
            "rust_mirror": "crates/jeo-bot-policy/src/scheduler_fsm.rs",
            "states": 5,
            "state_names": ["Idle", "Due", "Running", "Paused", "Completed"],
            "invariant": "Auto-pauses at 5 consecutive failures; catchup window 300s; max_concurrent=2"
        },
        {
            "name": "task_fsm",
            "crate_path": "rattle/crates/task_fsm",
            "rust_mirror": "crates/jeo-bot-policy/src/task_fsm.rs",
            "states": 6,
            "state_names": ["Queued", "Running", "NeedsConfirm", "Done", "Failed", "Cancelled"],
            "invariant": "36-pair transition matrix parity; MAX_CONCURRENT_TASKS=4, MAX_CONFIRM_OPTIONS=6"
        },
        {
            "name": "items_fsm",
            "crate_path": "rattle/crates/items_fsm",
            "rust_mirror": "crates/jeo-bot-policy/src/items_fsm.rs",
            "states": 6,
            "state_names": ["Planned", "Working", "Waiting", "NeedsYou", "Done", "Canceled"],
            "invariant": "36-pair .antt/.rt/.rs parity; 3d Waiting checkback (259200s); close guard"
        },
        {
            "name": "skill_lifecycle_fsm",
            "crate_path": "rattle/crates/skill_lifecycle_fsm",
            "rust_mirror": "crates/jeo-bot-policy/src/skill_lifecycle_fsm.rs",
            "states": 10,
            "state_names": ["Observed", "Draft", "Linted", "Evaluated", "NeedsConfirm", "Active", "Stale", "Quarantined", "Retired", "Rejected"],
            "invariant": "MIN_EVAL_RUBRIC_BPS=8000, MAX_CONCURRENT_DRAFTS=8, 14..30d quarantine grace"
        },
        {
            "name": "plugin_lifecycle_fsm",
            "crate_path": "rattle/crates/plugin_lifecycle_fsm",
            "rust_mirror": "crates/jeo-bot-policy/src/plugin_lifecycle_fsm.rs",
            "states": 7,
            "state_names": ["Discovered", "Verified", "Enabled", "Active", "Disabled", "Quarantined", "Revoked"],
            "invariant": "49-pair .antt/.rt/.rs parity; 15 caps max; 2000ms hook timeout; 6h kill-list TTL"
        },
        {
            "name": "webhook_ledger_fsm",
            "crate_path": "rattle/crates/webhook_ledger_fsm",
            "rust_mirror": "crates/jeo-bot-policy/src/webhook_ledger_fsm.rs",
            "states": 15,
            "state_names": ["Received", "Queued", "Ignored", "Paused", "Delivered", "Cancelled", "WaitingCapacity", "Started", "Folded", "Refused", "Missed", "Unavailable", "Completed", "Failed", "Unverifiable"],
            "invariant": "225-pair .antt/.rt/.rs parity; 100 KiB body cap; epoch fence; 200/hr hook, 300/hr acct, 10k/day"
        },
        {
            "name": "peer_acl_fsm",
            "crate_path": "rattle/crates/peer_acl_fsm",
            "rust_mirror": "crates/jeo-bot-policy/src/peer_acl_fsm.rs",
            "states": 6,
            "state_names": ["Unauthenticated", "Authenticated", "Scoped", "Denied", "Revoked", "Closed"],
            "invariant": "36-pair .antt/.rt/.rs parity; SO_PEERCRED/LOCAL_PEERCRED UID match; 256 KiB UDS frame cap; role method ACL"
        }
    ])
}

fn str_vec(v: &Value, key: &str) -> Option<Vec<String>> {
    v.get(key).and_then(Value::as_array).map(|arr| {
        arr.iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    })
}

fn has_soul_redaction_marker(soul: &str) -> bool {
    let lower = soul.to_ascii_lowercase();
    lower.contains("[redacted]") || lower.contains("[line left out:")
}

fn validate_soul_target_writable(home: &BotHome, slug: &str) -> Result<(), String> {
    jeo_bot_policy::validate_bot_slug(slug).map_err(|e| e.to_string())?;
    let dir = home.bot_dir(slug);
    let dir_meta =
        fs::symlink_metadata(&dir).map_err(|_| format!("bot '{slug}' directory does not exist"))?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return Err("bot directory must be a regular directory (symlinks rejected)".to_string());
    }
    let path = dir.join("SOUL.md");
    if let Ok(meta) = fs::symlink_metadata(&path) {
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err("SOUL.md must be a regular file (symlinks rejected)".to_string());
        }
    }
    Ok(())
}

fn load_mcp_server_cfg(home: &BotHome) -> Value {
    let p = mcp_server_config_path(home);
    let allow_writes = load_mcp_server_allow_writes(home);
    if let Ok(meta) = fs::symlink_metadata(&p) {
        if !meta.file_type().is_symlink() && meta.is_file() {
            if let Ok(raw) = fs::read_to_string(&p) {
                if let Ok(mut v) = serde_json::from_str::<Value>(&raw) {
                    if v.is_object() {
                        v["allow_writes"] = json!(allow_writes);
                        return v;
                    }
                }
            }
        }
    }
    json!({
        "allow_writes": allow_writes,
        "transport": "stdio",
        "bind": "127.0.0.1:4790",
    })
}

pub(crate) fn handle_wave45_request(
    home: &BotHome,
    method: &str,
    path: &str,
    query: &BTreeMap<String, String>,
    body: &[u8],
    ctx: &mut Wave45RuntimeCtx<'_>,
) -> ApiResp {
    let rest = strip_prefix_norm(path).unwrap_or(path);
    let orch = BotOrchestrator::new(home.clone());

    if let Some(vis_file) = match_visual_file_param(rest) {
        if method != "GET" {
            return (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            );
        }
        let Some(bot) = query
            .get("bot")
            .map(String::as_str)
            .filter(|s| !s.is_empty())
        else {
            return (400, "Bad Request", json!({ "error": "missing_bot" }));
        };
        let title = query
            .get("title")
            .map(String::as_str)
            .filter(|s| !s.is_empty());
        return match orch.render_inline_visual_file(bot, vis_file, title) {
            Ok(vis) => (200, "OK", json!({ "visual": vis })),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        };
    }

    if let Some(slug) = match_space_update_slug(rest) {
        if method != "POST" {
            return (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            );
        }
        let v = match parse_json(body) {
            Ok(x) => x,
            Err(r) => return r,
        };
        let access_mode = match s_opt(&v, "access_mode") {
            Some(s) => match AccessMode::from_str(s) {
                Ok(m) => Some(m),
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            },
            None => None,
        };
        let sandbox_mode = match s_opt(&v, "sandbox_mode") {
            Some(s) => match SandboxMode::from_str(s) {
                Ok(m) => Some(m),
                Err(e) => return (400, "Bad Request", json!({ "error": e })),
            },
            None => None,
        };
        return match orch.space_update(
            slug,
            SpaceUpdateRequest {
                display_name: s_opt(&v, "display_name").map(str::to_string),
                workspace_path: s_opt(&v, "workspace_path").map(PathBuf::from),
                default_bot: s_opt(&v, "default_bot").map(str::to_string),
                access_mode,
                kg_namespace: s_opt(&v, "kg_namespace").map(str::to_string),
                browser_profile_id: s_opt(&v, "browser_profile_id").map(str::to_string),
                sandbox_mode,
                archived: v.get("archived").and_then(Value::as_bool),
            },
        ) {
            Ok(space) => (200, "OK", json!({ "ok": true, "space": space })),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        };
    }

    if let Some(slug) = match_goal_sync_slug(rest) {
        if method != "POST" {
            return (
                405,
                "Method Not Allowed",
                json!({ "error": "method_not_allowed" }),
            );
        }
        let v = parse_json(body).unwrap_or_else(|_| json!({}));
        let space = s_opt(&v, "space_slug").or_else(|| s_opt(&v, "space"));
        let ws_ov = s_opt(&v, "workspace_path").map(PathBuf::from);
        return match orch.goal_sync_in_space(slug, space, ws_ov.as_deref()) {
            Ok((goal, direction)) => (
                200,
                "OK",
                json!({ "ok": true, "direction": direction, "goal": goal }),
            ),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        };
    }

    match (method, rest) {
        // ---- D1: Approvals & Safety ----
        ("GET", "/approvals") => {
            let status = match query
                .get("status")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            {
                Some(s) => match ApprovalDecisionStatus::from_str(s) {
                    Ok(st) => Some(st),
                    Err(e) => return (400, "Bad Request", json!({ "error": e })),
                },
                None => None,
            };
            let space = query
                .get("space")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match orch.approvals_list_unified(status, space) {
                Ok(items) => (
                    200,
                    "OK",
                    json!({ "approvals": items, "count": items.len() }),
                ),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/approvals/decide") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "id") else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            let approve = match v
                .get("decision")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_ascii_lowercase())
            {
                Some(ref s) if s == "approve" || s == "approved" => true,
                Some(ref s) if s == "deny" || s == "denied" => false,
                None => match v.get("approve").and_then(Value::as_bool) {
                    Some(b) => b,
                    None => {
                        return (
                            400,
                            "Bad Request",
                            json!({ "error": "missing_decision_or_approve" }),
                        )
                    }
                },
                Some(other) => {
                    return (
                        400,
                        "Bad Request",
                        json!({ "error": format!("invalid decision '{other}'") }),
                    )
                }
            };
            let scope = match s_opt(&v, "scope") {
                Some(s) => match ApprovalScope::from_str(s) {
                    Ok(sc) => sc,
                    Err(e) => return (400, "Bad Request", json!({ "error": e })),
                },
                None => ApprovalScope::Once,
            };
            let note = s_opt(&v, "note");
            match orch.approval_decide_unified(id, approve, scope, "owner_ui", note) {
                Ok(rec) => {
                    if let Some(st) = ctx.ui_state {
                        st.approvals_version.fetch_add(1, Ordering::SeqCst);
                    }
                    (200, "OK", json!({ "ok": true, "approval": rec }))
                }
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/approvals/revoke") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "id") else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            match orch.approval_revoke(id, "owner_ui", s_opt(&v, "note")) {
                Ok(rec) => {
                    if let Some(st) = ctx.ui_state {
                        st.approvals_version.fetch_add(1, Ordering::SeqCst);
                    }
                    (200, "OK", json!({ "ok": true, "approval": rec }))
                }
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/safety/screen") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let text = v.get("text").and_then(Value::as_str).unwrap_or("");
            let source = match s_opt(&v, "source") {
                Some(s) => match SafetySource::from_str(s) {
                    Ok(src) => src,
                    Err(e) => return (400, "Bad Request", json!({ "error": e })),
                },
                None => SafetySource::Unknown,
            };
            match orch.safety_screen(
                text,
                source,
                s_opt(&v, "session_id"),
                s_opt(&v, "space_slug").or_else(|| s_opt(&v, "space")),
                s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")),
                s_opt(&v, "canary"),
            ) {
                Ok(res) => (200, "OK", json!({ "ok": true, "result": res })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        // M-1: Owner-only taint reset (auth + CSRF/Origin protected, logged in activity_log).
        ("POST", "/safety/clear-taint") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            match orch.safety_clear_taint(
                s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")),
                s_opt(&v, "session_id").or_else(|| s_opt(&v, "session")),
                "owner_ui",
                s_opt(&v, "note"),
            ) {
                Ok(res) => (200, "OK", res),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- D2: Security Posture ----
        ("GET", "/security/posture") => {
            let mode = query
                .get("mode")
                .filter(|s| !s.is_empty())
                .and_then(|s| SandboxMode::from_str(s).ok());
            let egress = query
                .get("egress")
                .filter(|s| !s.is_empty())
                .and_then(|s| SandboxEgressPolicy::from_str(s).ok());
            let posture = orch.security_posture(mode, egress);
            (200, "OK", json!(posture))
        }

        // ---- D3: Host-Only Credential Capture & Vault ----
        ("POST", "/credentials/capture") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(kind) = s_opt(&v, "kind") else {
                return (400, "Bad Request", json!({ "error": "missing_kind" }));
            };
            let Some(scope) = s_opt(&v, "scope") else {
                return (400, "Bad Request", json!({ "error": "missing_scope" }));
            };
            let Some(secret) = v
                .get("secret")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            else {
                return (400, "Bad Request", json!({ "error": "missing_secret" }));
            };
            let receipt = orch.vault_capture(VaultCaptureRequest {
                space_slug: s_opt(&v, "space_slug")
                    .or_else(|| s_opt(&v, "space"))
                    .unwrap_or("default")
                    .to_string(),
                kind: kind.to_string(),
                scope: scope.to_string(),
                label: s_opt(&v, "label").unwrap_or("").to_string(),
                origin_pin: s_opt(&v, "origin_pin").map(str::to_string),
                secret: secret.to_string(),
                relay_handle: v
                    .get("relay_handle")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            });
            match receipt {
                Ok(r) => (
                    200,
                    "OK",
                    json!({
                        "ok": true,
                        "handle": r.handle,
                        "secret_echoed": false,
                        "entry": r.entry,
                    }),
                ),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/vault/status") => {
            let space = query
                .get("space")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match orch.vault_status(space) {
                Ok(st) => (200, "OK", json!(st)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/vault/revoke") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(id) = s_opt(&v, "id").or_else(|| s_opt(&v, "handle")) else {
                return (400, "Bad Request", json!({ "error": "missing_id" }));
            };
            match orch.vault_revoke(id) {
                Ok(Some(entry)) => (200, "OK", json!({ "ok": true, "entry": entry })),
                Ok(None) => (
                    404,
                    "Not Found",
                    json!({ "error": "vault_entry_not_found" }),
                ),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- D4: Activity Log, Upcoming, Spaces & Goals ----
        ("GET", "/activity") => {
            let cat = query
                .get("category")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let space = query
                .get("space")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let limit = query
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(100);
            match (
                orch.activity_list(cat, space, bot, limit),
                orch.activity_verify_chain(),
            ) {
                (Ok(entries), Ok(chain)) => {
                    (200, "OK", json!({ "entries": entries, "chain": chain }))
                }
                (Err(e), _) | (_, Err(e)) => {
                    (400, "Bad Request", json!({ "error": e.to_string() }))
                }
            }
        }
        // M-3: Audited owner-only tamper latch reset (auth + CSRF/Origin/Host protected).
        ("POST", "/activity/reset-latch") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(ack) = s_opt(&v, "ack").or_else(|| s_opt(&v, "reason")) else {
                return (400, "Bad Request", json!({ "error": "missing_ack_reason" }));
            };
            match orch.activity_reset_latch("owner_ui", ack) {
                Ok(entry) => {
                    let chain = orch.activity_verify_chain().ok();
                    (
                        200,
                        "OK",
                        json!({ "ok": true, "entry": entry, "chain": chain }),
                    )
                }
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/upcoming") => match orch.upcoming_queue() {
            Ok(items) => (
                200,
                "OK",
                json!({ "upcoming": items, "count": items.len() }),
            ),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        },
        ("GET", "/spaces") => {
            let include_archived = query
                .get("all")
                .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
            match orch.space_list(include_archived) {
                Ok(spaces) => (200, "OK", json!({ "spaces": spaces })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/spaces") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(slug) = s_opt(&v, "slug") else {
                return (400, "Bad Request", json!({ "error": "missing_slug" }));
            };
            let access_mode = match s_opt(&v, "access_mode") {
                Some(s) => match AccessMode::from_str(s) {
                    Ok(m) => m,
                    Err(e) => return (400, "Bad Request", json!({ "error": e })),
                },
                None => AccessMode::Readonly,
            };
            let sandbox_mode = match s_opt(&v, "sandbox_mode") {
                Some(s) => match SandboxMode::from_str(s) {
                    Ok(m) => m,
                    Err(e) => return (400, "Bad Request", json!({ "error": e })),
                },
                None => SandboxMode::Auto,
            };
            match orch.space_create(SpaceCreateRequest {
                slug: slug.to_string(),
                display_name: s_opt(&v, "display_name").map(str::to_string),
                workspace_path: s_opt(&v, "workspace_path")
                    .map(PathBuf::from)
                    .unwrap_or_default(),
                default_bot: s_opt(&v, "default_bot").map(str::to_string),
                access_mode,
                kg_namespace: s_opt(&v, "kg_namespace").map(str::to_string),
                sandbox_mode,
            }) {
                Ok(space) => (200, "OK", json!({ "ok": true, "space": space })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/goals") => {
            let space = query
                .get("space")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match orch.goal_list(space) {
                Ok(goals) => (200, "OK", json!({ "goals": goals })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/goals") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(slug) = s_opt(&v, "slug") else {
                return (400, "Bad Request", json!({ "error": "missing_slug" }));
            };
            let Some(title) = s_opt(&v, "title") else {
                return (400, "Bad Request", json!({ "error": "missing_title" }));
            };
            let criteria: Vec<String> = v
                .get("criteria")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            let ws_ov = s_opt(&v, "workspace_path").map(PathBuf::from);
            let overwrite = v.get("overwrite").and_then(Value::as_bool).unwrap_or(false);
            match orch.goal_create_opts(
                slug,
                s_opt(&v, "space_slug")
                    .or_else(|| s_opt(&v, "space"))
                    .unwrap_or("default"),
                title,
                s_opt(&v, "objective").unwrap_or(""),
                criteria,
                ws_ov.as_deref(),
                overwrite,
            ) {
                Ok(goal) => (200, "OK", json!({ "ok": true, "goal": goal })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- D5: Browser Tool & Profiles ----
        ("GET", "/browser/status") => {
            let space = query
                .get("space")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            match orch.browser_status(space) {
                Ok(st) => (200, "OK", json!(st)),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/browser/profiles") => match orch.browser_profile_list() {
            Ok(profiles) => (200, "OK", json!({ "profiles": profiles })),
            Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
        },
        ("POST", "/browser/profiles") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(space) = s_opt(&v, "space_slug").or_else(|| s_opt(&v, "space")) else {
                return (400, "Bad Request", json!({ "error": "missing_space_slug" }));
            };
            let res = if s_opt(&v, "action").is_some_and(|a| a.eq_ignore_ascii_case("reset")) {
                orch.browser_profile_reset(space)
            } else {
                orch.browser_profile_create(space)
            };
            match res {
                Ok(profile) => (200, "OK", json!({ "ok": true, "profile": profile })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/browser/snapshot") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            // M19: Loopback test override is strictly forbidden on the production HTTP API.
            if v.get("allow_loopback_for_test")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                return (
                    400,
                    "Bad Request",
                    json!({ "error": "allow_loopback_for_test_forbidden_on_http_api" }),
                );
            }
            let Some(url) = s_opt(&v, "url") else {
                return (400, "Bad Request", json!({ "error": "missing_url" }));
            };
            match orch.browser_snapshot(BrowserSnapshotRequest {
                space_slug: s_opt(&v, "space_slug")
                    .or_else(|| s_opt(&v, "space"))
                    .unwrap_or("default")
                    .to_string(),
                url: url.to_string(),
                engine: s_opt(&v, "engine").unwrap_or("auto").to_string(),
                allow_loopback_for_test: false,
                session_id: s_opt(&v, "session_id").map(str::to_string),
                bot_slug: s_opt(&v, "bot_slug")
                    .or_else(|| s_opt(&v, "bot"))
                    .map(str::to_string),
            }) {
                Ok(snap) => (200, "OK", json!({ "ok": true, "snapshot": snap })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- Wave 4.5B D1: Bots Config / Create / Import / Pause ----
        ("GET", "/bots/config") => {
            let templates: Vec<Value> = BOT_TEMPLATES
                .iter()
                .map(|(id, label)| json!({ "id": id, "label": label }))
                .collect();
            let slug_opt = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let bot = match slug_opt {
                Some(slug) => match orch.show_bot(slug) {
                    Ok(b) => Some(b),
                    Err(e) => return (404, "Not Found", json!({ "error": e.to_string() })),
                },
                None => orch.list_bots().ok().and_then(|v| v.into_iter().next()),
            };
            let (soul, soul_redacted, memory_preview_lines) = if let Some(ref b) = bot {
                let raw = home.read_soul(&b.slug).unwrap_or_default();
                let red = jeo_bot_policy::redact_secrets(&raw);
                let redacted = red.text != raw
                    || red.redacted_lines > 0
                    || red.dropped_key_blocks > 0
                    || red.scrubbed_urls > 0;
                let mem = home.read_memory_md_lines(&b.slug).unwrap_or_default();
                (red.text, redacted, mem.len())
            } else {
                (String::new(), false, 0)
            };
            (
                200,
                "OK",
                json!({
                    "bot": bot,
                    "soul": soul,
                    "soul_redacted": soul_redacted,
                    "memory_preview_lines": memory_preview_lines,
                    "templates": templates,
                    "bots": orch.list_bots().unwrap_or_default(),
                }),
            )
        }
        ("POST", "/bots/config") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let action = s_opt(&v, "action").unwrap_or("edit");
            match action {
                "create" => {
                    let Some(name) = s_opt(&v, "name") else {
                        return (400, "Bad Request", json!({ "error": "missing_name" }));
                    };
                    let Some(ws) = s_opt(&v, "workspace") else {
                        return (400, "Bad Request", json!({ "error": "missing_workspace" }));
                    };
                    let access_mode = match s_opt(&v, "access_mode") {
                        Some(s) => match AccessMode::from_str(s) {
                            Ok(m) => m,
                            Err(e) => return (400, "Bad Request", json!({ "error": e })),
                        },
                        None => AccessMode::Readonly,
                    };
                    let template_id = match s_opt(&v, "template_id") {
                        Some(tid) => {
                            if !BOT_TEMPLATES.iter().any(|(slug, _)| *slug == tid) {
                                return (
                                    400,
                                    "Bad Request",
                                    json!({ "error": format!("unknown template_id '{tid}'") }),
                                );
                            }
                            Some(tid.to_string())
                        }
                        None => None,
                    };
                    let soul = match v.get("soul").and_then(Value::as_str) {
                        Some(st) => {
                            if has_soul_redaction_marker(st) {
                                return (
                                    400,
                                    "Bad Request",
                                    json!({ "error": "refusing to save SOUL.md containing redaction markers" }),
                                );
                            }
                            Some(st.to_string())
                        }
                        None => None,
                    };
                    let agent = match v.get("agent") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(s)) if s.trim().is_empty() => None,
                        Some(Value::String(s)) => match CliAgentKind::from_str(s.trim()) {
                            Ok(a) => Some(a),
                            Err(e) => return (400, "Bad Request", json!({ "error": e })),
                        },
                        Some(_) => {
                            return (400, "Bad Request", json!({ "error": "invalid_agent" }))
                        }
                    };
                    let role = match v.get("role") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(s)) if s.trim().is_empty() => None,
                        Some(Value::String(s)) => match AgentRole::from_str(s.trim()) {
                            Ok(r) => Some(r),
                            Err(e) => return (400, "Bad Request", json!({ "error": e })),
                        },
                        Some(_) => return (400, "Bad Request", json!({ "error": "invalid_role" })),
                    };
                    let thinking = match v.get("thinking") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(s)) if s.trim().is_empty() || s.trim() == "auto" => None,
                        Some(Value::String(s)) => match ThinkingLevel::from_str(s.trim()) {
                            Ok(t) => Some(t),
                            Err(e) => return (400, "Bad Request", json!({ "error": e })),
                        },
                        Some(_) => {
                            return (
                                400,
                                "Bad Request",
                                json!({ "error": "invalid_thinking_level" }),
                            )
                        }
                    };
                    let provider_norm = match v.get("provider") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(s)) => {
                            let p = s.trim();
                            if p.to_ascii_lowercase().starts_with("router:") {
                                return (
                                    400,
                                    "Bad Request",
                                    json!({
                                        "error": "per-bot router:<profile> is not supported on bot config; use 'router' and choose a router profile per task/run or in router.json"
                                    }),
                                );
                            }
                            if p.is_empty() || p.eq_ignore_ascii_case("auto") {
                                None
                            } else {
                                let canon = match jeo_bot_bots::canonicalize_session_provider(p) {
                                    Ok(c) => c,
                                    Err(e) => {
                                        return (
                                            400,
                                            "Bad Request",
                                            json!({ "error": e.to_string() }),
                                        );
                                    }
                                };
                                if let Ok(a) = CliAgentKind::from_str(&canon) {
                                    Some(a.provider_name().to_string())
                                } else {
                                    Some(canon)
                                }
                            }
                        }
                        Some(_) => {
                            return (400, "Bad Request", json!({ "error": "invalid_provider" }))
                        }
                    };
                    let model_norm = match v.get("model") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(s)) => {
                            let m = s.trim();
                            if m.is_empty() {
                                None
                            } else {
                                Some(m.to_string())
                            }
                        }
                        Some(_) => {
                            return (400, "Bad Request", json!({ "error": "invalid_model" }))
                        }
                    };
                    if let Some(ref m) = model_norm {
                        if let Err(e) = jeo_bot_policy::validate_router_model_name(m) {
                            return (400, "Bad Request", json!({ "error": e.to_string() }));
                        }
                        let explicit_router = provider_norm
                            .as_deref()
                            .is_some_and(|p| p.eq_ignore_ascii_case("router"));
                        let has_explicit_named =
                            !explicit_router && (agent.is_some() || provider_norm.is_some());
                        if !has_explicit_named {
                            return (
                                400,
                                "Bad Request",
                                json!({ "error": "model requires an explicit named provider" }),
                            );
                        }
                    }
                    match orch.create_bot(CreateBotParams {
                        name: name.to_string(),
                        slug: s_opt(&v, "slug").map(str::to_string),
                        description: s_opt(&v, "description").map(str::to_string),
                        access_mode,
                        workspace: PathBuf::from(ws),
                        model: model_norm,
                        provider: provider_norm,
                        agent,
                        role,
                        orca_account: s_opt(&v, "orca_account").map(str::to_string),
                        managed_account: s_opt(&v, "managed_account").map(str::to_string),
                        coding_workspace: s_opt(&v, "coding_workspace").map(str::to_string),
                        thinking,
                        template_id,
                        soul,
                        tools_allow: str_vec(&v, "tools_allow"),
                        skills_allow: str_vec(&v, "skills_allow"),
                        skills_dirs: str_vec(&v, "skills_dirs"),
                        allow_mcp_in_readonly: v
                            .get("allow_mcp_in_readonly")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    }) {
                        Ok(bot) => {
                            if let Some(st) = ctx.ui_state {
                                st.bot_state_version.fetch_add(1, Ordering::SeqCst);
                            }
                            (200, "OK", json!({ "ok": true, "bot": bot }))
                        }
                        Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
                    }
                }
                "import" => {
                    let source = s_opt(&v, "source").map(PathBuf::from);
                    if let Some(ref p) = source {
                        let meta = match std::fs::symlink_metadata(p) {
                            Ok(m) => m,
                            Err(e) => {
                                return (
                                    400,
                                    "Bad Request",
                                    json!({
                                        "error": format!(
                                            "import source path not found or unreadable: {e}"
                                        )
                                    }),
                                );
                            }
                        };
                        if meta.file_type().is_symlink() {
                            return (
                                400,
                                "Bad Request",
                                json!({
                                    "error": format!("refusing symlink import source '{}'", p.display())
                                }),
                            );
                        }
                        if !meta.is_dir() {
                            return (
                                400,
                                "Bad Request",
                                json!({
                                    "error": format!("import source is not a directory '{}'", p.display())
                                }),
                            );
                        }
                        if let Err(e) = std::fs::read_dir(p) {
                            return (
                                400,
                                "Bad Request",
                                json!({
                                    "error": format!("import source unreadable: {e}")
                                }),
                            );
                        }
                    }
                    let dry =
                        ctx.dry_run || v.get("dry_run").and_then(Value::as_bool).unwrap_or(true);
                    match orch.import_bots(source.as_deref(), dry) {
                        Ok(rep) => {
                            if rep.sources.is_empty() {
                                return (
                                    400,
                                    "Bad Request",
                                    json!({
                                        "error": "no importable bots found at the specified source path",
                                        "report": rep
                                    }),
                                );
                            }
                            if !dry && rep.imported.is_empty() {
                                return (
                                    400,
                                    "Bad Request",
                                    json!({
                                        "error": "no bots were imported (already exist or skipped)",
                                        "report": rep
                                    }),
                                );
                            }
                            if !dry {
                                if let Some(st) = ctx.ui_state {
                                    st.bot_state_version.fetch_add(1, Ordering::SeqCst);
                                }
                            }
                            (200, "OK", json!({ "ok": true, "report": rep }))
                        }
                        Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
                    }
                }
                "pause" | "resume" => {
                    let Some(slug) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "slug")) else {
                        return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
                    };
                    match orch.edit_bot(
                        slug,
                        EditBotParams {
                            name: None,
                            description: None,
                            access_mode: None,
                            workspace: None,
                            model: None,
                            provider: None,
                            agent: None,
                            role: None,
                            orca_account: None,
                            managed_account: None,
                            coding_workspace: None,
                            thinking: None,
                            paused: Some(action == "pause"),
                            allow_mcp_in_readonly: None,
                            tools_allow: None,
                            skills_allow: None,
                            skills_dirs: None,
                            clear_provider: false,
                            clear_agent: false,
                            clear_role: false,
                            clear_model: false,
                            clear_managed_account: false,
                        },
                    ) {
                        Ok(bot) => {
                            if let Some(st) = ctx.ui_state {
                                st.bot_state_version.fetch_add(1, Ordering::SeqCst);
                            }
                            (200, "OK", json!({ "ok": true, "bot": bot }))
                        }
                        Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
                    }
                }
                "edit" => {
                    let Some(slug) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "slug")) else {
                        return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
                    };
                    let access_mode = match s_opt(&v, "access_mode") {
                        Some(s) => match AccessMode::from_str(s) {
                            Ok(m) => Some(m),
                            Err(e) => return (400, "Bad Request", json!({ "error": e })),
                        },
                        None => None,
                    };
                    let role = match s_opt(&v, "role") {
                        Some(s) => match AgentRole::from_str(s) {
                            Ok(r) => Some(r),
                            Err(e) => return (400, "Bad Request", json!({ "error": e })),
                        },
                        None => None,
                    };
                    let mut edit_agent = match s_opt(&v, "agent") {
                        Some(s) => match CliAgentKind::from_str(s) {
                            Ok(a) => Some(a),
                            Err(e) => return (400, "Bad Request", json!({ "error": e })),
                        },
                        None => None,
                    };
                    let thinking = match v.get("thinking") {
                        None => None,
                        Some(Value::Null) => Some(None),
                        Some(Value::String(s)) if s.trim().is_empty() || s.trim() == "auto" => {
                            Some(None)
                        }
                        Some(Value::String(s)) => match ThinkingLevel::from_str(s.trim()) {
                            Ok(t) => Some(Some(t)),
                            Err(e) => return (400, "Bad Request", json!({ "error": e })),
                        },
                        Some(_) => {
                            return (
                                400,
                                "Bad Request",
                                json!({ "error": "invalid_thinking_level" }),
                            )
                        }
                    };
                    // M-3 + L-3: Validate SOUL.md redaction markers and symlink safety BEFORE mutating bot.json!
                    let soul_update = v.get("soul").and_then(Value::as_str);
                    if let Some(soul_text) = soul_update {
                        if has_soul_redaction_marker(soul_text) {
                            return (
                                400,
                                "Bad Request",
                                json!({ "error": "refusing to save SOUL.md containing redaction markers" }),
                            );
                        }
                        if let Err(e) = validate_soul_target_writable(home, slug) {
                            return (400, "Bad Request", json!({ "error": e }));
                        }
                    }
                    // L-1: Validate provider & model atomically BEFORE mutating bot.json or SOUL.md!
                    let mut clear_provider = v
                        .get("clear_provider")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let mut clear_agent = v
                        .get("clear_agent")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let mut clear_model = v
                        .get("clear_model")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let mut clear_managed_account = v
                        .get("clear_managed_account")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    let mut edit_provider: Option<String> = None;
                    let mut edit_model: Option<String> = match v.get("model") {
                        None | Some(Value::Null) => None,
                        Some(Value::String(s)) => {
                            let m = s.trim();
                            if m.is_empty() {
                                clear_model = true;
                                None
                            } else {
                                Some(m.to_string())
                            }
                        }
                        Some(_) => {
                            return (400, "Bad Request", json!({ "error": "invalid_model" }));
                        }
                    };
                    let mut provider_field_present = false;
                    if let Some(pv) = v.get("provider") {
                        match pv {
                            Value::Null => {}
                            Value::String(raw) => {
                                provider_field_present = true;
                                let p = raw.trim();
                                if p.to_ascii_lowercase().starts_with("router:") {
                                    return (
                                        400,
                                        "Bad Request",
                                        json!({
                                            "error": "per-bot router:<profile> is not supported on bot config; use 'router' and choose a router profile per task/run or in router.json"
                                        }),
                                    );
                                }
                                if p.is_empty() || p.eq_ignore_ascii_case("auto") {
                                    if edit_model.is_some() {
                                        return (
                                            400,
                                            "Bad Request",
                                            json!({ "error": "model requires an explicit named provider" }),
                                        );
                                    }
                                    clear_provider = true;
                                    clear_agent = true;
                                    clear_model = true;
                                    clear_managed_account = true;
                                    edit_provider = None;
                                    edit_agent = None;
                                    edit_model = None;
                                } else {
                                    let canon = match jeo_bot_bots::canonicalize_session_provider(p)
                                    {
                                        Ok(c) => c,
                                        Err(e) => {
                                            return (
                                                400,
                                                "Bad Request",
                                                json!({ "error": e.to_string() }),
                                            );
                                        }
                                    };
                                    if canon == "router" {
                                        if edit_model.is_some() {
                                            return (
                                                400,
                                                "Bad Request",
                                                json!({ "error": "model requires an explicit named provider" }),
                                            );
                                        }
                                        edit_provider = Some("router".to_string());
                                        edit_agent = None;
                                        edit_model = None;
                                        clear_agent = true;
                                        clear_model = true;
                                    } else if let Ok(a) = CliAgentKind::from_str(&canon) {
                                        edit_agent = Some(a);
                                        edit_provider = Some(a.provider_name().to_string());
                                        clear_agent = false;
                                    } else {
                                        edit_provider = Some(canon);
                                        clear_agent = true;
                                    }
                                }
                            }
                            _ => {
                                return (
                                    400,
                                    "Bad Request",
                                    json!({ "error": "invalid_provider" }),
                                );
                            }
                        }
                    }
                    if let Some(ref m) = edit_model {
                        if let Err(e) = jeo_bot_policy::validate_router_model_name(m) {
                            return (400, "Bad Request", json!({ "error": e.to_string() }));
                        }
                        if !provider_field_present {
                            let existing_named = !clear_provider
                                && (edit_agent.is_some()
                                    || orch
                                        .show_bot(slug)
                                        .ok()
                                        .and_then(|b| b.provider)
                                        .as_deref()
                                        .is_some_and(|p| {
                                            !p.is_empty() && !p.eq_ignore_ascii_case("router")
                                        }));
                            if !existing_named {
                                return (
                                    400,
                                    "Bad Request",
                                    json!({ "error": "model requires an explicit named provider" }),
                                );
                            }
                        }
                    }
                    let updated = orch.edit_bot(
                        slug,
                        EditBotParams {
                            name: s_opt(&v, "name").map(str::to_string),
                            description: v
                                .get("description")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                            access_mode,
                            workspace: s_opt(&v, "workspace").map(PathBuf::from),
                            model: edit_model,
                            provider: edit_provider,
                            agent: edit_agent,
                            role,
                            orca_account: s_opt(&v, "orca_account").map(str::to_string),
                            managed_account: s_opt(&v, "managed_account").map(str::to_string),
                            coding_workspace: v
                                .get("coding_workspace")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                            thinking,
                            paused: v.get("paused").and_then(Value::as_bool),
                            allow_mcp_in_readonly: v
                                .get("allow_mcp_in_readonly")
                                .and_then(Value::as_bool),
                            tools_allow: str_vec(&v, "tools_allow"),
                            skills_allow: str_vec(&v, "skills_allow"),
                            skills_dirs: str_vec(&v, "skills_dirs"),
                            clear_provider,
                            clear_agent,
                            clear_role: v
                                .get("clear_role")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            clear_model,
                            clear_managed_account,
                        },
                    );
                    match updated {
                        Ok(bot) => {
                            if let Some(soul_text) = soul_update {
                                if let Err(e) = home.write_soul(&bot.slug, soul_text) {
                                    return (400, "Bad Request", json!({ "error": e.to_string() }));
                                }
                            }
                            if let Some(st) = ctx.ui_state {
                                st.bot_state_version.fetch_add(1, Ordering::SeqCst);
                            }
                            let raw_soul = home.read_soul(&bot.slug).unwrap_or_default();
                            let red = jeo_bot_policy::redact_secrets(&raw_soul);
                            let soul_redacted = red.text != raw_soul
                                || red.redacted_lines > 0
                                || red.dropped_key_blocks > 0
                                || red.scrubbed_urls > 0;
                            (
                                200,
                                "OK",
                                json!({ "ok": true, "bot": bot, "soul": red.text, "soul_redacted": soul_redacted }),
                            )
                        }
                        Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
                    }
                }
                other => (
                    400,
                    "Bad Request",
                    json!({ "error": format!("unknown bot config action '{other}'") }),
                ),
            }
        }

        // ---- Wave 4.5B D1: Multi-Bot Rooms (`room_fsm`) ----
        ("GET", "/rooms") => {
            let rooms = match orch.room_list() {
                Ok(r) => r,
                Err(e) => return (400, "Bad Request", json!({ "error": e.to_string() })),
            };
            let detail = query
                .get("room")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
                .and_then(|rid| orch.room_history(rid, 100).ok())
                .map(|(room, messages, handoffs)| {
                    json!({ "room": room, "messages": messages, "handoffs": handoffs })
                });
            (200, "OK", json!({ "rooms": rooms, "detail": detail }))
        }
        ("POST", "/rooms/create") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(name) = s_opt(&v, "name") else {
                return (400, "Bad Request", json!({ "error": "missing_name" }));
            };
            let members = str_vec(&v, "members").unwrap_or_default();
            let max_hops = v.get("max_hops").and_then(Value::as_u64).unwrap_or(4) as u32;
            let max_turns = v.get("max_turns").and_then(Value::as_u64).unwrap_or(12) as u32;
            match orch.room_create(name, &members, max_hops, max_turns) {
                Ok(room) => {
                    if let Some(st) = ctx.ui_state {
                        st.rooms_version.fetch_add(1, Ordering::SeqCst);
                    }
                    (200, "OK", json!({ "ok": true, "room": room }))
                }
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/rooms/members") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(room_id) = s_opt(&v, "room_id") else {
                return (400, "Bad Request", json!({ "error": "missing_room_id" }));
            };
            let add = str_vec(&v, "add").unwrap_or_default();
            let remove = str_vec(&v, "remove").unwrap_or_default();
            let db = match home.open_db() {
                Ok(d) => d,
                Err(e) => {
                    return (
                        500,
                        "Internal Server Error",
                        json!({ "error": e.to_string() }),
                    )
                }
            };
            match db.update_room_members(room_id, &add, &remove) {
                Ok(room) => {
                    if let Some(st) = ctx.ui_state {
                        st.rooms_version.fetch_add(1, Ordering::SeqCst);
                    }
                    (200, "OK", json!({ "ok": true, "room": room }))
                }
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/rooms/post") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(room_id) = s_opt(&v, "room_id") else {
                return (400, "Bad Request", json!({ "error": "missing_room_id" }));
            };
            let Some(text) = s_opt(&v, "text") else {
                return (400, "Bad Request", json!({ "error": "missing_text" }));
            };
            let dry = ctx.dry_run || v.get("dry_run").and_then(Value::as_bool).unwrap_or(false);
            let opts = AskOptions {
                dry_run: dry,
                ..AskOptions::default()
            };
            match orch.room_post(room_id, "owner", text, &opts) {
                Ok(out) => {
                    if let Some(st) = ctx.ui_state {
                        st.rooms_version.fetch_add(1, Ordering::SeqCst);
                    }
                    (200, "OK", json!({ "ok": true, "outcome": out }))
                }
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/rooms/stop") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(room_id) = s_opt(&v, "room_id") else {
                return (400, "Bad Request", json!({ "error": "missing_room_id" }));
            };
            match orch.room_stop(room_id) {
                Ok(res) => {
                    if let Some(st) = ctx.ui_state {
                        st.rooms_version.fetch_add(1, Ordering::SeqCst);
                    }
                    (200, "OK", json!({ "ok": true, "result": res }))
                }
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }

        // ---- Wave 4.5B D1: Smart Router, Proxy Status & MCP Server ----
        ("GET", "/router/config") => {
            let status = orch.router_status(false, 20, None).ok();
            let config = home.load_router_config().ok().flatten();
            (
                200,
                "OK",
                json!({
                    "configured": config.is_some(),
                    "config": config,
                    "status": status,
                    "thinking_precedence": ["session", "bot.json", "router.json"],
                    "profiles": RouterProfile::ALL.iter().map(|p| p.as_str()).collect::<Vec<_>>(),
                    "strategies": ["priority", "cost", "local_first", "task_auto"],
                }),
            )
        }
        ("POST", "/router/config") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let action = s_opt(&v, "action").unwrap_or("update_strategy");
            match action {
                "update_strategy" => {
                    let mut cfg = home.load_router_config().ok().flatten().unwrap_or_default();
                    if let Some(st) = s_opt(&v, "strategy") {
                        match RoutingStrategy::from_str(st) {
                            Ok(s) => cfg.strategy = s,
                            Err(e) => return (400, "Bad Request", json!({ "error": e })),
                        }
                    }
                    if let Some(p) = s_opt(&v, "default_profile") {
                        match RouterProfile::from_str(p) {
                            Ok(pr) => cfg.default_profile = pr,
                            Err(e) => return (400, "Bad Request", json!({ "error": e })),
                        }
                    }
                    if let Some(t) = s_opt(&v, "default_thinking") {
                        match ThinkingLevel::from_str(t) {
                            Ok(th) => cfg.default_thinking = th,
                            Err(e) => return (400, "Bad Request", json!({ "error": e })),
                        }
                    }
                    if let Some(h) = v.get("max_fallback_hops").and_then(Value::as_u64) {
                        cfg.max_fallback_hops = (h as u32).clamp(1, 5);
                    }
                    match home.save_router_config(&cfg) {
                        Ok(saved) => {
                            if let Some(st) = ctx.ui_state {
                                st.bot_state_version.fetch_add(1, Ordering::SeqCst);
                            }
                            (200, "OK", json!({ "ok": true, "config": saved }))
                        }
                        Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
                    }
                }
                "add_route" => {
                    let Some(provider) = s_opt(&v, "provider") else {
                        return (400, "Bad Request", json!({ "error": "missing_provider" }));
                    };
                    let Some(model) = s_opt(&v, "model") else {
                        return (400, "Bad Request", json!({ "error": "missing_model" }));
                    };
                    let profiles: Vec<RouterProfile> = str_vec(&v, "profiles")
                        .unwrap_or_else(|| vec!["default".to_string()])
                        .into_iter()
                        .filter_map(|s| RouterProfile::from_str(&s).ok())
                        .collect();
                    let cost_tier = s_opt(&v, "cost_tier").and_then(|s| CostTier::from_str(s).ok());
                    match orch.router_add(jeo_bot_bots::AddRouteParams {
                        provider: provider.to_string(),
                        model: model.to_string(),
                        profiles,
                        priority: v.get("priority").and_then(Value::as_u64).map(|n| n as u32),
                        cost_tier,
                        api_key_env: s_opt(&v, "api_key_env").map(str::to_string),
                        base_url: s_opt(&v, "base_url").map(str::to_string),
                        max_context_tokens: v
                            .get("max_context_tokens")
                            .and_then(Value::as_u64)
                            .map(|n| n as u32),
                        cooldown_secs: v.get("cooldown_secs").and_then(Value::as_u64),
                    }) {
                        Ok(saved) => {
                            if let Some(st) = ctx.ui_state {
                                st.bot_state_version.fetch_add(1, Ordering::SeqCst);
                            }
                            (200, "OK", json!({ "ok": true, "config": saved }))
                        }
                        Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
                    }
                }
                "remove_route" => {
                    let Some(provider) = s_opt(&v, "provider") else {
                        return (400, "Bad Request", json!({ "error": "missing_provider" }));
                    };
                    let Some(model) = s_opt(&v, "model") else {
                        return (400, "Bad Request", json!({ "error": "missing_model" }));
                    };
                    match orch.router_remove(provider, model) {
                        Ok(saved) => {
                            if let Some(st) = ctx.ui_state {
                                st.bot_state_version.fetch_add(1, Ordering::SeqCst);
                            }
                            (200, "OK", json!({ "ok": true, "config": saved }))
                        }
                        Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
                    }
                }
                "reset_health" => {
                    let prov = s_opt(&v, "provider");
                    match orch.router_reset_health(prov) {
                        Ok(reset) => (200, "OK", json!({ "ok": true, "reset_count": reset })),
                        Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
                    }
                }
                other => (
                    400,
                    "Bad Request",
                    json!({ "error": format!("unknown router action '{other}'") }),
                ),
            }
        }
        ("GET", "/proxy/status") => (
            200,
            "OK",
            json!({
                "active_proxy_conns": ctx.active_proxy_conns,
                "max_proxy_conns": crate::MAX_PROXY_CONNS,
                "max_request_body_bytes": jeo_bot_policy::MAX_PROXY_REQUEST_BODY_BYTES,
                "max_multimodal_body_bytes": jeo_bot_policy::MAX_PROXY_MULTIMODAL_BODY_BYTES,
                "max_tools": jeo_bot_policy::MAX_PROXY_TOOLS,
                "max_tool_schema_bytes": jeo_bot_policy::MAX_PROXY_TOOL_SCHEMA_BYTES,
                "max_images_per_request": jeo_bot_policy::MAX_PROXY_IMAGES_PER_REQUEST,
                "max_image_decoded_bytes": jeo_bot_policy::MAX_PROXY_IMAGE_DECODED_BYTES,
                "max_messages": jeo_bot_policy::MAX_PROXY_MESSAGES,
                "bind_addr": ctx.ui_state.map(|s| s.bound_addr.to_string()).unwrap_or_else(|| "127.0.0.1".to_string()),
                "endpoints": [
                    { "method": "POST", "path": "/v1/chat/completions", "compat": "OpenAI Chat Completions" },
                    { "method": "POST", "path": "/v1/messages", "compat": "Anthropic Messages" },
                    { "method": "GET", "path": "/v1/models", "compat": "Model Discovery" },
                    { "method": "GET", "path": "/v1/router/status", "compat": "Smart Router Telemetry" }
                ],
                "non_vision_422_note": "Text-only CLI backends return HTTP 422 when image blocks are supplied (preventing silent multimodal drop)."
            }),
        ),
        ("GET", "/mcp/server") => {
            let cfg = load_mcp_server_cfg(home);
            let tools = mcp_server_tool_definitions();
            let tool_count = tools.as_array().map_or(0, Vec::len);
            let allow_writes = cfg
                .get("allow_writes")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let stdio_snippet = if allow_writes {
                "jeo-bot mcp serve --stdio --allow-writes\n# or HTTP: jeo-bot mcp serve --http 127.0.0.1:8788 --token-env JEO_MCP_TOKEN --allow-writes"
            } else {
                "jeo-bot mcp serve --stdio --read-only\n# or HTTP: jeo-bot mcp serve --http 127.0.0.1:8788 --token-env JEO_MCP_TOKEN --read-only"
            };
            (
                200,
                "OK",
                json!({
                    "config": cfg,
                    "tools": tools,
                    "tool_count": tool_count,
                    "redaction_guaranteed": true,
                    "stdio_snippet": stdio_snippet,
                }),
            )
        }
        ("POST", "/mcp/server") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let mut cfg = load_mcp_server_cfg(home);
            if let Some(aw) = v.get("allow_writes").and_then(Value::as_bool) {
                cfg["allow_writes"] = json!(aw);
            }
            if let Some(tr) = s_opt(&v, "transport") {
                if matches!(tr, "stdio" | "http") {
                    cfg["transport"] = json!(tr);
                }
            }
            let raw = serde_json::to_vec_pretty(&cfg).unwrap_or_default();
            if let Err(e) = write_private_file(&mcp_server_config_path(home), &raw) {
                return (
                    500,
                    "Internal Server Error",
                    json!({ "error": e.to_string() }),
                );
            }
            if let Ok(db) = home.open_db() {
                let _ =
                    db.append_audit_event("mcp_server", "config_update", None, None, cfg.clone());
            }
            let tools = mcp_server_tool_definitions();
            (
                200,
                "OK",
                json!({
                    "ok": true,
                    "config": cfg,
                    "tools": tools,
                    "tool_count": tools.as_array().map_or(0, Vec::len),
                }),
            )
        }

        // ---- Wave 4.5B D1: Connectors Outbox, Memory, Home Chats, KG, Slack Cards ----
        ("GET", "/connectors/outbox") => {
            let status_filter = query
                .get("status")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
                .and_then(|s| OutboxStatus::from_str(s).ok());
            match home
                .open_db()
                .and_then(|db| db.list_connector_reply_outbox(status_filter, 100))
            {
                Ok(items) => (200, "OK", json!({ "outbox": items, "count": items.len() })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/memory/md") => {
            let Some(bot) = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            let content = home.read_memory_md(bot).unwrap_or_default();
            let stats = orch.memory_stats(bot).ok();
            let entries = orch.memory_list(Some(bot), 50).unwrap_or_default();
            (
                200,
                "OK",
                json!({
                    "bot_slug": bot,
                    "content": content,
                    "stats": stats,
                    "entries": entries,
                }),
            )
        }
        ("GET", "/memory/search") => {
            let Some(bot) = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
            else {
                return (400, "Bad Request", json!({ "error": "missing_bot" }));
            };
            let q = query.get("q").map(String::as_str).unwrap_or("");
            match orch.memory_search(q, Some(bot), 25) {
                Ok(hits) => (200, "OK", json!({ "bot_slug": bot, "hits": hits })),
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/home-chats") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let person = query
                .get("person")
                .map(String::as_str)
                .filter(|s| !s.is_empty());
            let all = query.get("all").is_some_and(|v| v == "1" || v == "true");
            match orch.home_chat_list_for_caller(bot, "owner", person, all) {
                Ok(chats) => (200, "OK", json!({ "chats": chats })),
                Err(e) => (403, "Forbidden", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/home-chats/new") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let Some(bot) = s_opt(&v, "bot_slug").or_else(|| s_opt(&v, "bot")) else {
                return (400, "Bad Request", json!({ "error": "missing_bot_slug" }));
            };
            if let Some(claimed) = s_opt(&v, "actor") {
                if !claimed.eq_ignore_ascii_case("owner") {
                    return (
                        403,
                        "Forbidden",
                        json!({ "error": "actor_impersonation_refused" }),
                    );
                }
            }
            let person = s_opt(&v, "person").unwrap_or("owner");
            let title = s_opt(&v, "title");
            match orch.home_chat_new(bot, person, "owner", title) {
                Ok(chat) => (200, "OK", json!({ "ok": true, "chat": chat })),
                Err(e) => (403, "Forbidden", json!({ "error": e.to_string() })),
            }
        }
        ("GET", "/kg/search") => {
            let bot = query
                .get("bot")
                .map(String::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("secretary");
            let q = query.get("q").map(String::as_str).unwrap_or("").trim();
            match KgDb::open(&home.kg_db_path()) {
                Ok(kg) => {
                    let stats = kg.stats(Some(bot)).ok();
                    let turns = if q.is_empty() {
                        kg.list_recent_episodic_turns(bot, 20).unwrap_or_default()
                    } else {
                        kg.search_episodic_turns(bot, q, 20).unwrap_or_default()
                    };
                    let code_hits = if q.is_empty() {
                        Vec::new()
                    } else {
                        kg.search_code_chunks(bot, q, None, 12).unwrap_or_default()
                    };
                    (
                        200,
                        "OK",
                        json!({
                            "bot_slug": bot,
                            "query": q,
                            "stats": stats,
                            "turns": turns,
                            "code_hits": code_hits,
                        }),
                    )
                }
                Err(e) => (400, "Bad Request", json!({ "error": e.to_string() })),
            }
        }
        ("POST", "/slack-cards/validate") => {
            let v = match parse_json(body) {
                Ok(x) => x,
                Err(r) => return r,
            };
            let card_val = v.get("card").unwrap_or(&v);
            match validate_slack_card(card_val) {
                Ok(card) => (
                    200,
                    "OK",
                    json!({ "valid": true, "card": card, "issues": [] }),
                ),
                Err(issues) => (
                    200,
                    "OK",
                    json!({ "valid": false, "card": Value::Null, "issues": issues }),
                ),
            }
        }

        // ---- Wave 4.5B D1: Rattle Parity & Wave 5 Cloud Preview ----
        ("GET", "/security/rattle") => {
            let mode = query
                .get("mode")
                .filter(|s| !s.is_empty())
                .and_then(|s| SandboxMode::from_str(s).ok());
            let egress = query
                .get("egress")
                .filter(|s| !s.is_empty())
                .and_then(|s| SandboxEgressPolicy::from_str(s).ok());
            let posture = orch.security_posture(mode, egress);
            (
                200,
                "OK",
                json!({
                    "posture": posture,
                    "pinned_commit": RATTLE_UPSTREAM_COMMIT,
                    "rattle_compiler_executed": false,
                    "rattle_note": "Static parity verified only; formal Rattle/AnTT proof checking requires x86-64 Linux + Bazel (rattleCompilerExecuted: false on macOS arm64).",
                    "fsms": rattle_fsms_manifest(),
                }),
            )
        }
        ("GET", "/cloud/status") => {
            let sessions = ctx
                .ui_state
                .map(|s| s.session_summaries())
                .unwrap_or_default();
            let (bind_str, is_loopback) = ctx
                .ui_state
                .map(|s| (s.bound_addr.to_string(), s.bound_addr.ip().is_loopback()))
                .unwrap_or_else(|| ("127.0.0.1".to_string(), true));
            (
                200,
                "OK",
                json!({
                    "wave5_preview": true,
                    "phase_5a_self_host": {
                        "bind_addr": bind_str,
                        "is_loopback": is_loopback,
                        "tls_status": "not_configured_loopback_http",
                        "tailscale_status": "not_configured",
                        "wal_mode": true,
                        "litestream_status": "preview_not_configured",
                        "max_ui_sessions": crate::ui::MAX_UI_SESSIONS,
                        "active_ui_session_count": sessions.len(),
                        "active_ui_sessions": sessions,
                        "max_sse_conns": crate::ui::MAX_SSE_CONNS,
                        "active_sse_conns": ctx.active_sse_conns,
                        "max_proxy_conns": crate::MAX_PROXY_CONNS,
                        "active_proxy_conns": ctx.active_proxy_conns,
                    },
                    "phase_5b_relay": {
                        "available": false,
                        "status": "preview_planned_wave5",
                        "note": "jeo-edge outbound WSS relay, X25519 host pubkey fingerprint, and pairing QR land in Wave 5B."
                    },
                    "phase_5c_managed_vm": {
                        "available": false,
                        "status": "preview_planned_wave5",
                        "policy_note": "BYOK/API-only in managed MicroVMs; consumer OAuth login prohibited."
                    }
                }),
            )
        }
        ("POST", "/cloud/logout-all") => {
            let revoked_count = ctx.ui_state.map(|s| s.revoke_all_sessions()).unwrap_or(0);
            ctx.clear_cookie = ctx.ui_state.is_some();
            (
                200,
                "OK",
                json!({ "ok": true, "revoked_count": revoked_count }),
            )
        }

        _ => (
            405,
            "Method Not Allowed",
            json!({ "error": "method_not_allowed" }),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::serve_ui_with_listener;
    use jeo_bot_store::random_hex;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::Arc;

    fn raw_http(addr: std::net::SocketAddr, req: &str) -> String {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut buf = String::new();
        let _ = s.read_to_string(&mut buf);
        buf
    }

    #[test]
    fn wave45_api_enforces_auth_csrf_origin_no_store_and_zero_secret_echo() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-w45-api-{}", random_hex(6).unwrap()));
        let home = BotHome::new(dir.join("home"));
        home.init().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let token = "tok_wave45_test_0123456789abcdef0123456789";
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let home_c = home.clone();
        let stop_c = Arc::clone(&stop);
        let tok_c = token.to_string();
        let handle = std::thread::spawn(move || {
            let _ = serve_ui_with_listener(
                home_c, listener, addr, tok_c, None, true, None, 500, None, stop_c,
            );
        });
        std::thread::sleep(std::time::Duration::from_millis(80));

        // 1. Unauthenticated returns 401
        let r401 = raw_http(
            addr,
            &format!("GET /api/ui/security/posture HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n", addr.port()),
        );
        assert!(r401.starts_with("HTTP/1.1 401"), "got: {r401}");

        // 2. Cookie session exchange
        let auth_body = format!("{{\"token\":\"{token}\"}}");
        let r_auth = raw_http(
            addr,
            &format!(
                "POST /api/ui/auth HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{auth_body}",
                addr.port(),
                auth_body.len()
            ),
        );
        assert!(r_auth.starts_with("HTTP/1.1 200"), "got: {r_auth}");
        let cookie_line = r_auth
            .lines()
            .find(|l| l.to_ascii_lowercase().starts_with("set-cookie:"))
            .unwrap();
        let cookie = cookie_line
            .split(':')
            .nth(1)
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .trim()
            .to_string();
        let auth_json: Value =
            serde_json::from_str(r_auth.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let csrf = auth_json["csrf_token"].as_str().unwrap().to_string();

        // 3. All 23 Wave 4.5 POST routes enforce 401 unauth, 403 without CSRF, 403 foreign Origin, and 403 foreign Host
        let post_routes = [
            "/api/ui/approvals/decide",
            "/api/ui/approvals/revoke",
            "/api/ui/safety/screen",
            "/api/ui/safety/clear-taint",
            "/api/ui/credentials/capture",
            "/api/ui/vault/revoke",
            "/api/ui/activity/reset-latch",
            "/api/ui/spaces",
            "/api/ui/spaces/main/update",
            "/api/ui/goals",
            "/api/ui/goals/g1/sync",
            "/api/ui/browser/profiles",
            "/api/ui/browser/snapshot",
            "/api/ui/bots/config",
            "/api/ui/rooms/create",
            "/api/ui/rooms/members",
            "/api/ui/rooms/post",
            "/api/ui/rooms/stop",
            "/api/ui/router/config",
            "/api/ui/mcp/server",
            "/api/ui/home-chats/new",
            "/api/ui/slack-cards/validate",
            "/api/ui/cloud/logout-all",
        ];
        for route in post_routes {
            let unauth = raw_http(
                addr,
                &format!(
                    "POST {route} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
                    addr.port()
                ),
            );
            assert!(
                unauth.starts_with("HTTP/1.1 401"),
                "route {route} unauth returned: {unauth}"
            );
            let no_csrf = raw_http(
                addr,
                &format!(
                    "POST {route} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
                    addr.port()
                ),
            );
            assert!(
                no_csrf.starts_with("HTTP/1.1 403"),
                "route {route} without CSRF returned: {no_csrf}"
            );
            let bad_origin = raw_http(
                addr,
                &format!(
                    "POST {route} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nOrigin: https://evil.example\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
                    addr.port()
                ),
            );
            assert!(
                bad_origin.starts_with("HTTP/1.1 403"),
                "route {route} with foreign origin returned: {bad_origin}"
            );
            let bad_host = raw_http(
                addr,
                &format!(
                    "POST {route} HTTP/1.1\r\nHost: evil.example:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}",
                    addr.port()
                ),
            );
            assert!(
                bad_host.starts_with("HTTP/1.1 403"),
                "route {route} with foreign host returned: {bad_host}"
            );
        }

        // 3b. Verify Wave 4.5B GET endpoints (rattle, proxy, mcp/server, cloud without raw cookie SID)
        for get_route in [
            "/api/ui/security/rattle",
            "/api/ui/proxy/status",
            "/api/ui/mcp/server",
            "/api/ui/cloud/status",
            "/api/ui/router/config",
            "/api/ui/rooms",
            "/api/ui/bots/config",
            "/api/ui/connectors/outbox",
        ] {
            let r_get = raw_http(
                addr,
                &format!(
                    "GET {get_route} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n",
                    addr.port()
                ),
            );
            assert!(
                r_get.starts_with("HTTP/1.1 200"),
                "GET {get_route} failed: {r_get}"
            );
            let raw_sid = cookie.split('=').nth(1).unwrap_or("");
            if !raw_sid.is_empty() {
                assert!(
                    !r_get.contains(raw_sid),
                    "GET {get_route} leaked raw session ID!"
                );
            }
        }

        // 4. Credential capture returns Cache-Control: no-store, opaque handle, and ZERO secret echo
        let secret = "api_secret_do_not_echo_9911";
        let cap_body = json!({
            "space_slug": "main",
            "kind": "api_key",
            "scope": "openai",
            "secret": secret,
        })
        .to_string();
        let r_cap = raw_http(
            addr,
            &format!(
                "POST /api/ui/credentials/capture HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cap_body}",
                addr.port(),
                cap_body.len()
            ),
        );
        assert!(r_cap.starts_with("HTTP/1.1 200"), "got: {r_cap}");
        assert!(
            r_cap
                .to_ascii_lowercase()
                .contains("cache-control: no-store"),
            "missing Cache-Control: no-store in {r_cap}"
        );
        assert!(!r_cap.contains(secret), "secret echoed in HTTP response!");
        assert!(r_cap.contains("jeo_vault_"));

        // 5. M19: /api/ui/browser/snapshot rejects allow_loopback_for_test: true
        let snap_body = json!({
            "space_slug": "main",
            "url": "http://127.0.0.1:8080/",
            "allow_loopback_for_test": true,
        })
        .to_string();
        let r_snap = raw_http(
            addr,
            &format!(
                "POST /api/ui/browser/snapshot HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{snap_body}",
                addr.port(),
                snap_body.len()
            ),
        );
        assert!(
            r_snap.starts_with("HTTP/1.1 400")
                && r_snap.contains("allow_loopback_for_test_forbidden_on_http_api"),
            "expected M19 rejection, got: {r_snap}"
        );

        // 6. M-2: visuals path traversal rejected with 400
        let evil_vis = dir.join("evil").join("visuals");
        std::fs::create_dir_all(&evil_vis).unwrap();
        std::fs::write(evil_vis.join("x.html"), "<h1>evil</h1>").unwrap();
        let r_trav1 = raw_http(
            addr,
            &format!(
                "GET /api/ui/visuals/x.html?bot=../../evil HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n",
                addr.port()
            ),
        );
        assert!(
            r_trav1.starts_with("HTTP/1.1 400"),
            "M-2 rel traversal: {r_trav1}"
        );
        let abs_evil = dir.join("evil").to_string_lossy().to_string();
        let trav2_body = json!({ "bot_slug": abs_evil, "file": "x.html" }).to_string();
        let r_trav2 = raw_http(
            addr,
            &format!(
                "POST /api/ui/visuals/render HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{trav2_body}",
                addr.port(),
                trav2_body.len()
            ),
        );
        assert!(
            r_trav2.starts_with("HTTP/1.1 400"),
            "M-2 abs traversal: {r_trav2}"
        );

        // 7. L-4: create rejects unknown template_id and invalid access_mode
        let ws_ok = dir.join("ws-bot");
        std::fs::create_dir_all(&ws_ok).unwrap();
        let bad_tpl = json!({
            "action": "create",
            "name": "BadTpl",
            "workspace": ws_ok.to_string_lossy(),
            "template_id": "nonexistent-template"
        })
        .to_string();
        let r_btpl = raw_http(
            addr,
            &format!(
                "POST /api/ui/bots/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{bad_tpl}",
                addr.port(),
                bad_tpl.len()
            ),
        );
        assert!(
            r_btpl.starts_with("HTTP/1.1 400"),
            "L-4 bad template: {r_btpl}"
        );
        let bad_am = json!({
            "action": "create",
            "name": "BadMode",
            "workspace": ws_ok.to_string_lossy(),
            "access_mode": "godmode"
        })
        .to_string();
        let r_bam = raw_http(
            addr,
            &format!(
                "POST /api/ui/bots/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{bad_am}",
                addr.port(),
                bad_am.len()
            ),
        );
        assert!(
            r_bam.starts_with("HTTP/1.1 400"),
            "L-4 bad access_mode: {r_bam}"
        );

        // 8. M-3 + L-3: soul_redacted flag, [redacted] rejection, and atomic symlink SOUL rejection
        let ok_bot = json!({
            "action": "create",
            "name": "SafeBot",
            "slug": "safebot",
            "workspace": ws_ok.to_string_lossy(),
            "template_id": "security-auditor"
        })
        .to_string();
        let r_okb = raw_http(
            addr,
            &format!(
                "POST /api/ui/bots/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ok_bot}",
                addr.port(),
                ok_bot.len()
            ),
        );
        assert!(r_okb.starts_with("HTTP/1.1 200"), "create safebot: {r_okb}");
        let soul_path = home.bot_dir("safebot").join("SOUL.md");
        std::fs::write(
            &soul_path,
            "# SafeBot\napi_key=sk-proj-1234567890abcdef1234567890abcdef\n",
        )
        .unwrap();
        let r_cfg_get = raw_http(
            addr,
            &format!(
                "GET /api/ui/bots/config?bot=safebot HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n",
                addr.port()
            ),
        );
        assert!(r_cfg_get.starts_with("HTTP/1.1 200"));
        let cfg_v: Value =
            serde_json::from_str(r_cfg_get.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(cfg_v["soul_redacted"], json!(true));
        let red_edit = json!({
            "action": "edit",
            "bot_slug": "safebot",
            "soul": cfg_v["soul"]
        })
        .to_string();
        let r_red = raw_http(
            addr,
            &format!(
                "POST /api/ui/bots/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{red_edit}",
                addr.port(),
                red_edit.len()
            ),
        );
        assert!(
            r_red.starts_with("HTTP/1.1 400"),
            "M-3 redacted save: {r_red}"
        );
        #[cfg(unix)]
        {
            let dec = dir.join("decoy.md");
            std::fs::write(&dec, "decoy").unwrap();
            std::fs::remove_file(&soul_path).unwrap();
            std::os::unix::fs::symlink(&dec, &soul_path).unwrap();
            let sym_edit = json!({
                "action": "edit",
                "bot_slug": "safebot",
                "name": "MutatedName",
                "soul": "# clean"
            })
            .to_string();
            let r_sym = raw_http(
                addr,
                &format!(
                    "POST /api/ui/bots/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{sym_edit}",
                    addr.port(),
                    sym_edit.len()
                ),
            );
            assert!(
                r_sym.starts_with("HTTP/1.1 400"),
                "L-3 symlink soul: {r_sym}"
            );
            assert_eq!(home.load_bot("safebot").unwrap().name, "SafeBot");
        }

        // 9. L-2: MCP server snippet includes valid transport flag (--stdio / --http)
        let r_mcp = raw_http(
            addr,
            &format!(
                "GET /api/ui/mcp/server HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n",
                addr.port()
            ),
        );
        assert!(r_mcp.starts_with("HTTP/1.1 200"));
        let mcp_v: Value = serde_json::from_str(r_mcp.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let snip = mcp_v["stdio_snippet"].as_str().unwrap_or("");
        assert!(
            snip.contains("--stdio") && snip.contains("--http"),
            "L-2 snippet: {snip}"
        );

        // 10. L-6: Missing and empty import paths return 400
        let missing_imp = json!({
            "action": "import",
            "source": dir.join("does-not-exist").to_string_lossy(),
            "dry_run": true
        })
        .to_string();
        let r_mimp = raw_http(
            addr,
            &format!(
                "POST /api/ui/bots/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{missing_imp}",
                addr.port(),
                missing_imp.len()
            ),
        );
        assert!(
            r_mimp.starts_with("HTTP/1.1 400"),
            "L-6 missing import: {r_mimp}"
        );
        let empty_dir = dir.join("empty-import");
        std::fs::create_dir_all(&empty_dir).unwrap();
        let empty_imp = json!({
            "action": "import",
            "source": empty_dir.to_string_lossy(),
            "dry_run": true
        })
        .to_string();
        let r_eimp = raw_http(
            addr,
            &format!(
                "POST /api/ui/bots/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{empty_imp}",
                addr.port(),
                empty_imp.len()
            ),
        );
        assert!(
            r_eimp.starts_with("HTTP/1.1 400"),
            "L-6 empty import: {r_eimp}"
        );

        // 11. L-7: Invalid agent, role, or thinking on bot create return 400
        for bad_field in [
            json!({"action": "create", "name": "BadAgent", "workspace": ws_ok.to_string_lossy(), "agent": "nonexistent_cli"}),
            json!({"action": "create", "name": "BadRole", "workspace": ws_ok.to_string_lossy(), "role": "wizard"}),
            json!({"action": "create", "name": "BadThink", "workspace": ws_ok.to_string_lossy(), "thinking": "galaxy"}),
        ] {
            let body_s = bad_field.to_string();
            let r_bad = raw_http(
                addr,
                &format!(
                    "POST /api/ui/bots/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_s}",
                    addr.port(),
                    body_s.len()
                ),
            );
            assert!(
                r_bad.starts_with("HTTP/1.1 400"),
                "L-7 bad create {body_s}: {r_bad}"
            );
        }

        // 12. R3 L-1: set-provider auto reset + atomic invalid provider rejection on edit
        let set_prov_ok = json!({
            "action": "edit",
            "bot_slug": "safebot",
            "provider": "openai",
            "model": "gpt-4.1-mini"
        })
        .to_string();
        let r_spo = raw_http(
            addr,
            &format!(
                "POST /api/ui/bots/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{set_prov_ok}",
                addr.port(),
                set_prov_ok.len()
            ),
        );
        assert!(
            r_spo.starts_with("HTTP/1.1 200"),
            "L-1 set provider: {r_spo}"
        );
        assert_eq!(
            home.load_bot("safebot").unwrap().provider.as_deref(),
            Some("openai")
        );
        let reset_auto = json!({ "bot": "safebot", "mode": "auto" }).to_string();
        let r_ra = raw_http(
            addr,
            &format!(
                "POST /api/ui/bots/set-provider HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reset_auto}",
                addr.port(),
                reset_auto.len()
            ),
        );
        assert!(
            r_ra.starts_with("HTTP/1.1 200"),
            "L-1 mode auto reset: {r_ra}"
        );
        assert_eq!(home.load_bot("safebot").unwrap().provider, None);
        // Replace symlinked SOUL with normal file to test atomic invalid-provider refusal
        let _ = std::fs::remove_file(&soul_path);
        std::fs::write(&soul_path, "# SafeBot Orig\n").unwrap();
        let bad_prov_edit = json!({
            "action": "edit",
            "bot_slug": "safebot",
            "access_mode": "full",
            "provider": "bogus_provider_xyz",
            "soul": "# Mutated Soul\n"
        })
        .to_string();
        let r_bpe = raw_http(
            addr,
            &format!(
                "POST /api/ui/bots/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{bad_prov_edit}",
                addr.port(),
                bad_prov_edit.len()
            ),
        );
        assert!(
            r_bpe.starts_with("HTTP/1.1 400"),
            "L-1 bad provider atomic reject: {r_bpe}"
        );
        assert_eq!(
            home.load_bot("safebot").unwrap().access_mode,
            AccessMode::Readonly
        );
        assert_eq!(
            std::fs::read_to_string(&soul_path).unwrap(),
            "# SafeBot Orig\n"
        );

        // 13. R4 L-1: reject router:<profile> and model without explicit named provider atomically
        for (path, bad_body) in [
            (
                "/api/ui/bots/config",
                json!({ "action": "edit", "bot_slug": "safebot", "access_mode": "full", "provider": "router:fast", "soul": "# Mutated\n" }),
            ),
            (
                "/api/ui/bots/config",
                json!({ "action": "edit", "bot_slug": "safebot", "access_mode": "full", "provider": "", "model": "gpt-4.1", "soul": "# Mutated\n" }),
            ),
            (
                "/api/ui/bots/config",
                json!({ "action": "edit", "bot_slug": "safebot", "access_mode": "full", "provider": "auto", "model": "gpt-4.1", "soul": "# Mutated\n" }),
            ),
            (
                "/api/ui/bots/config",
                json!({ "action": "edit", "bot_slug": "safebot", "access_mode": "full", "provider": "router", "model": "gpt", "soul": "# Mutated\n" }),
            ),
            (
                "/api/ui/bots/config",
                json!({ "action": "create", "name": "BadProf", "workspace": dir.to_string_lossy(), "provider": "router:fast" }),
            ),
            (
                "/api/ui/bots/config",
                json!({ "action": "create", "name": "BadMod", "workspace": dir.to_string_lossy(), "model": "gpt-4.1" }),
            ),
            (
                "/api/ui/bots/set-provider",
                json!({ "bot": "safebot", "provider": "router:fast" }),
            ),
            (
                "/api/ui/bots/set-provider",
                json!({ "bot": "safebot", "mode": "router:fast" }),
            ),
            (
                "/api/ui/bots/set-provider",
                json!({ "bot": "safebot", "provider": "", "model": "gpt-4.1" }),
            ),
            (
                "/api/ui/bots/set-provider",
                json!({ "bot": "safebot", "provider": "router", "model": "gpt" }),
            ),
            (
                "/api/ui/bots/set-provider",
                json!({ "bot": "safebot", "mode": "auto", "model": "gpt-4.1" }),
            ),
        ] {
            let payload_s = bad_body.to_string();
            let resp = raw_http(
                addr,
                &format!(
                    "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload_s}",
                    addr.port(),
                    payload_s.len()
                ),
            );
            assert!(
                resp.starts_with("HTTP/1.1 400"),
                "R4 L-1 expected 400 for {path} {payload_s}: {resp}"
            );
            assert_eq!(
                home.load_bot("safebot").unwrap().access_mode,
                AccessMode::Readonly
            );
            assert_eq!(
                std::fs::read_to_string(&soul_path).unwrap(),
                "# SafeBot Orig\n"
            );
        }
        // Empty provider + empty model clears cleanly (200); router without model saves (200).
        for ok_body in [
            json!({ "action": "edit", "bot_slug": "safebot", "provider": "router", "model": "" }),
            json!({ "action": "edit", "bot_slug": "safebot", "provider": "", "model": "" }),
        ] {
            let s = ok_body.to_string();
            let r = raw_http(
                addr,
                &format!(
                    "POST /api/ui/bots/config HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nCookie: {cookie}\r\nX-Jeo-Csrf-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{s}",
                    addr.port(),
                    s.len()
                ),
            );
            assert!(r.starts_with("HTTP/1.1 200"), "R4 L-1 ok {s}: {r}");
        }
        assert_eq!(home.load_bot("safebot").unwrap().provider, None);
        assert_eq!(home.load_bot("safebot").unwrap().model, None);

        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = TcpStream::connect(addr);
        let _ = handle.join();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
