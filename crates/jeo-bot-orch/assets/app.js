(function () {
  "use strict";

  const SVG_NS = "http://www.w3.org/2000/svg";
  const STORAGE_THEME_KEY = "jeo_ui_theme";
  const STORAGE_LANG_KEY = "jeo_ui_lang";
  const DEFAULT_PROFILES = ["default", "fast", "coding", "reasoning", "cheap", "local"];
  const DEFAULT_THINKING = ["auto", "off", "low", "medium", "high", "max"];
  const COMMON_PINNED_PRESETS = [
    "anthropic/claude-sonnet-4-5",
    "anthropic/claude-opus-4-6",
    "openai/gpt-5",
    "openai/gpt-4.1",
    "google/gemini-2.5-pro",
    "google/gemini-2.5-flash",
    "ollama/llama3.3"
  ];
  const CUSTOM_PINNED_VALUE = "__custom_pinned__";
  const SSE_BASE_BACKOFF_MS = 1000;
  const SSE_MAX_BACKOFF_MS = 15000;
  const TOAST_TTL_MS = 4200;
  const VIEWS = ["chat", "tasks", "skills", "ontology", "jev", "cua", "items", "orch", "automations", "sessions", "plugins", "tools", "connectors", "webhooks", "suggestions", "memory"];

  const I18N = {
    en: {
      title: "jeo-bot — Control Dashboard",
      authTitle: "Sign in to Web UI",
      authSubtitle: "Enter the session token printed by the local server. Authentication uses an HttpOnly SameSite=Strict cookie and is never saved to browser storage.",
      authTokenLabel: "UI Access Token",
      authTokenPlaceholder: "Paste access token",
      authSubmit: "Unlock Dashboard",
      authSubmitting: "Verifying…",
      authErrEmpty: "Please enter an access token.",
      authErr401: "Invalid token (401). Check the token and try again.",
      authErr429: "Too many failed attempts (429). Please wait before retrying.",
      authErrGeneric: "Authentication failed",
      groupBots: "Bots",
      groupWorkspace: "Workspace",
      groupEvolve: "Self-Evolving & JEV",
      navChat: "Chat",
      navTasks: "Tasks & Queue",
      navSkills: "Skills HITL",
      navOntology: "Knowledge & Ontology",
      navJev: "JEV Routing & RTK",
      navCua: "Browser & CUA Gate",
      viewTasksSubtitle: "Monitor queued, running, completed, and pending confirmation tasks across bots.",
      viewSkillsSubtitle: "Owner-gated promotion, retirement, and quarantine recovery with SHA-256 verification.",
      viewOntologySubtitle: "kg.db schema drift monitoring, storage capacity, invariant checks, and Ring-16 snapshots.",
      viewJevSubtitle: "Live System-1 routing telemetry, circuit breakers, bulkhead queue, Receipt v2, and RTK compression savings.",
      viewCuaSubtitle: "Fail-closed opt-in execution guardrails, Receipt v2 coverage, and denial audit trail.",
      needsYou: "Needs you",
      refresh: "Refresh",
      openNav: "Open navigation",
      closeNav: "Close navigation",
      closeInspector: "Close inspector",
      inspectorTitle: "Task Inspector",
      labelMode: "Mode",
      labelThinking: "Thinking",
      groupProfiles: "Router Profiles",
      groupAgents: "OAuth Models [OAuth]",
      groupApiModels: "API & Local Models [API/Local]",
      groupRoutes: "Configured Routes",
      groupPresets: "Common Presets",
      groupCurrent: "Current Mode",
      customPinnedOption: "Custom pinned…",
      apply: "Apply",
      cancel: "Cancel",
      cancelling: "Cancelling…",
      confirmAction: "Confirm",
      customPinnedPlaceholder: "provider/model",
      customPinnedInvalid: "Enter a valid provider/model value (for example: openai/gpt-4.1).",
      execLive: "LIVE",
      execDryRun: "DRY-RUN",
      execObserver: "OBSERVER",
      execInFlight: "in flight",
      sseConnecting: "Connecting",
      sseLive: "Live",
      sseReconnecting: "Reconnecting",
      sseDisconnected: "Disconnected",
      sseAuth: "Auth required",
      langToggle: "KO",
      themeToLight: "Light",
      themeToDark: "Dark",
      signOut: "Sign out",
      summaryAccess: "Access",
      summaryRoute: "Route",
      summaryThinking: "Thinking",
      summaryMemory: "Memory",
      summaryRouter: "Router",
      botPaused: "paused",
      botCore: "core",
      botRecall: "recall",
      searchPlaceholder: "Search tasks, #id, @bot…",
      filterAll: "All",
      filterNeedsConfirm: "Needs you",
      filterRunning: "Running",
      filterQueued: "Queued",
      filterDone: "Done",
      filterFailed: "Failed",
      filterCancelled: "Cancelled",
      filterBot: "Current Bot",
      emptyTasks: "No tasks match the active filter or search.",
      needsConfirmTitle: "Needs you — Pending Decisions",
      needsConfirmHint: "Select a choice (1-based, matching CLI tasks confirm):",
      inlineConfirmMorePrefix: "+",
      inlineConfirmMoreSuffix: " more pending → Tasks",
      confirming: "Submitting…",
      viewDetail: "Inspect",
      replyTurn: "Reply",
      parentContinuing: "Continuing from #",
      parentClearAria: "Start a fresh turn without parent context",
      threadResetHint: "Showing tasks after #",
      threadEmpty: "No messages in this thread yet. Send a prompt below to start.",
      threadCountSuffix: "turns",
      youLabel: "You",
      statusQueued: "queued",
      statusRunning: "running",
      statusNeedsConfirm: "needs confirm",
      statusDone: "done",
      statusFailed: "failed",
      statusCancelled: "cancelled",
      waitingQueued: "Queued for execution…",
      waitingRunning: "Working…",
      waitingStagePrefix: "Stage: ",
      composerPlaceholder: "Send a prompt to the active bot…",
      dryRunLabel: "Dry-run",
      dryRunForced: "Dry-run (server locked)",
      requireConfirmLabel: "Require confirm",
      composerHint: "Enter to send · Shift+Enter newline",
      resetChat: "/new Reset",
      send: "Send",
      sending: "Sending…",
      untitledTask: "(untitled)",
      detailEmpty: "Select Inspect on any task or turn to view metadata, output, and event timeline.",
      detailNoEvents: "No events recorded yet.",
      fieldMode: "Mode",
      fieldDryRun: "Dry-run",
      fieldRoute: "Provider / Model",
      fieldRouteSummary: "Route Summary",
      fieldReqThinking: "Requested Thinking",
      fieldEffThinking: "Effective Thinking",
      fieldStage: "Stage",
      fieldFallbacks: "Fallbacks",
      fieldLatency: "Latency",
      fieldParent: "Parent Task",
      fieldCreated: "Created",
      fieldStarted: "Started",
      fieldFinished: "Finished",
      fieldUpdated: "Updated",
      secThinkingNote: "Thinking Note",
      secConfirm: "Confirmation",
      secPrompt: "Prompt",
      secResult: "Result",
      secError: "Error",
      secEvents: "Event Timeline",
      choiceSelected: "Selected",
      yes: "yes",
      no: "no",
      toastTaskCreated: "Queued task #",
      toastTaskCancelled: "Cancelled task #",
      toastConfirmSent: "Confirmation submitted for #",
      toastConfigUpdated: "Updated bot configuration.",
      toastChatReset: "Chat thread reset after #",
      toastNeedsConfirm: "Action needed: confirm task #",
      toastSignedOut: "Signed out.",
      toastNoBot: "Select a bot before sending.",
      toastEmptyPrompt: "Enter a prompt first.",
      toastLoadFailed: "Request failed",
      toastNoPending: "No pending confirmations right now.",
      networkError: "Network error — server unreachable",
      thinkingInheritPrefix: "default (",
      reasonCancelledUi: "cancelled from Web UI",
      evolveEmpty: "No self-evolving telemetry recorded yet.",
      evolveNoSkills: "No pending NeedsConfirm or quarantined skills.",
      evolveNoAllSkills: "No skills registered for this bot yet.",
      evolveNoSnapshots: "No ontology snapshots yet.",
      evolveNoDecisions: "No recent in-process JEV decisions recorded yet.",
      evolveNoReceipts: "No Receipt v2 entries yet.",
      evolveNoDenials: "No CUA denials recorded.",
      evolveDriftHalted: "DRIFT HALTED — auto-promotion suspended. Review violations and roll back if needed.",
      evolveOwnerConfirm: "I confirm as owner (HITL)",
      evolveOwnerConfirmRequired: "Check the owner confirmation box first.",
      evolveApprove: "Approve",
      evolveReject: "Reject",
      evolveDefer: "Defer",
      evolveRestore: "Restore",
      evolveRollback: "Rollback",
      evolveRollbackPromptPrefix: "Confirm rollback to v",
      evolveRollbackPromptSuffix: "? Current types and predicates not in this snapshot will be deprecated.",
      evolvePending: "Pending Approvals",
      evolveQuarantined: "Quarantined Recovery",
      evolveAllSkills: "Registered Skills",
      evolveActiveSuffix: "active",
      evolveTypes: "Types",
      evolvePredicates: "Predicates",
      evolveEntities: "Entities",
      evolveEdges: "Edges",
      evolveDrift: "Drift Score",
      evolveDriftThreshold: "Threshold",
      evolveKgSize: "kg.db Capacity",
      evolveViolations: "Invariant Violations",
      evolveSnapshots: "Ring-16 Snapshots",
      evolveMode: "JEV Mode",
      evolveBulkhead: "Bulkhead",
      evolveBulkheadBusy: "busy",
      evolveBulkheadIdle: "idle",
      evolveBulkheadQueue: "waiters",
      evolveCache: "Cache",
      evolveBreakers: "Circuit Breakers",
      evolveNoBreakers: "No live breaker telemetry yet (triggers after first in-process JEV call).",
      evolveBreakerErrs: "err",
      evolveRtkSaved: "RTK Saved",
      evolveRtkRuns: "runs",
      evolveRtkTokens: "est. tokens",
      evolveRtkOrig: "Original",
      evolveRtkComp: "Compressed",
      evolveP2Eval: "Idle P2 Eval",
      evolveP2Ok: "completed",
      evolveP2Yield: "yielded",
      evolveP2Def: "deferred",
      evolveRecentDecisions: "Recent Routing Decisions",
      evolveReceipts: "Receipt v2 Audit",
      evolveShadow: "Shadow Comparison",
      evolveColOp: "Operation",
      evolveColLane: "Lane",
      evolveColBackend: "Backend",
      evolveColVerdict: "Verdict",
      evolveColLatency: "Latency",
      evolveColReceipt: "Receipt",
      evolveColSkill: "Skill",
      evolveColState: "State",
      evolveColOrigin: "Origin",
      evolveColRev: "Rev",
      evolveColScore: "Score",
      evolveCuaEnabled: "Opt-in Status",
      evolveCuaDisabledHero: "DISABLED (Opt-in Required)",
      evolveCuaDisabledDesc: "Browser and OS GUI execution stays fail-closed unless cua.enabled = true is explicitly configured. No external GUI driver ships in this build.",
      evolveCuaEnabledHero: "ENABLED (Policy-Gated)",
      evolveCuaEnabledDesc: "All actions pass through fail-closed risk policy, LoopGuard, and JEV Receipt v2 auditing.",
      evolveCuaDisabled: "disabled",
      evolveCuaEnabledBadge: "enabled",
      evolveCuaCoverage: "Receipt v2 Coverage",
      evolveCuaAllowed: "Allowed",
      evolveCuaDenied: "Denied",
      evolveCuaConfirm: "Needs Confirm",
      evolveCuaLimits: "Guardrails",
      evolveDenials: "Recent Denials",
      evolveCuaAllReceipts: "Recent Gate Receipts",
      evolveLintFindings: "Lint Findings",
      evolveGrace: "Quarantine Grace",
      evolveEvalD3: "D3 Stage-2 Preserved",
      evolveEvalRubric: "Rubric Score",
      evolveEvalDelta: "Comparative Delta",
      evolveEvalPass: "PASS",
      evolveEvalFail: "FAIL",
      evolveHashSha: "SHA-256",
      evolveHashReceipt: "Receipt",
      evolveHashMismatch: "ON-DISK HASH MISMATCH",
      evolveHashExpand: "Click to expand or collapse full hash",
      evolveToastSkillDone: "Skill decision applied: ",
      evolveToastRestored: "Quarantined skill restored: ",
      evolveToastRollback: "Ontology rolled back to v",
      evolveRattleNote: "rattleCompilerExecuted: false (macOS arm64 static parity check only)",
      agentsSectionTitle: "OAuth & API Providers / Models",
      agentsSectionSubtitle: "Manage OAuth CLI sessions and API/local providers (0600 credentials vault or env vars). Raw API keys are never echoed or stored in browser storage.",
      agentsRefreshBtn: "Refresh Providers",
      agentsSyncBtn: "Sync to Router",
      agentsRefreshing: "Refreshing…",
      agentsSyncing: "Syncing…",
      agentsLoading: "Checking OAuth CLI sessions and API providers…",
      agentsEmpty: "No CLI agent status available yet.",
      providersOauthSubhead: "OAuth CLI Providers",
      providersApiSubhead: "API & Local Providers",
      providersOauthBadge: "OAuth",
      providersApiBadge: "API",
      providersLocalBadge: "Local",
      providersConfigured: "Configured",
      providersStoredKeyBadge: "Stored Key (0600)",
      providersEnvReadyBadge: "Env Ready",
      providersNotConfigured: "Not configured",
      providersSummaryOauth: "OAuth ready",
      providersSummaryApi: "API/Local ready",
      providersAuthSourceLabel: "Auth source",
      providersAuthStoredKey: "Stored API Key (0600 vault)",
      providersAuthEnvVar: "Environment Variable",
      providersAuthLocal: "Local loopback (no key)",
      providersApiKeyLabel: "API Key (masked; never echoed)",
      providersApiKeyPlaceholder: "Enter API key to save securely…",
      providersApiKeyReplacePlaceholder: "Stored key set — enter new key to replace…",
      providersEnvVarLabel: "Env var name",
      providersModelLabel: "Model ID (curated or custom)",
      providersModelCustomPlaceholder: "Custom model ID…",
      providersBaseUrlLabel: "Base URL (optional, SSRF-validated)",
      providersSaveBtn: "Save",
      providersUseBotBtn: "Use for Bot",
      providersSetPrimaryBtn: "Set Primary",
      providersRemoveBtn: "Remove",
      providersSaving: "Saving…",
      providersRemoving: "Removing…",
      providersToastSaved: "Saved provider configuration: ",
      providersToastRemoved: "Removed provider configuration: ",
      providersToastSelected: "Selected provider/model: ",
      providersKeyRequired: "Enter an API key or switch to Environment Variable mode.",
      providersVaultErrorTitle: "Credentials vault error",
      providersVaultErrorHint: "Repair or replace ~/.jeo-bot/credentials.json, then click Refresh. OAuth CLI agents remain available below.",
      providersVaultErrorBadge: "Vault error",
      agentsLoggedIn: "Logged in",
      agentsSignedOut: "Signed out",
      agentsNotInstalled: "Not installed",
      agentsModelsCount: "models",
      agentsDiscoveredTag: "discovered",
      agentsCatalogTag: "catalog",
      agentsLockedCount: "locked",
      agentsOrcaReady: "Orca Bridge",
      agentsOrcaOffline: "Orca Offline",
      agentsOrcaAccountLabel: "Orca account",
      agentsOrcaNote: "Orca selection applies to Orca launches; direct CLI requires CLI sign-in.",
      agentsManagedAccountLabel: "jeo-bot managed account",
      agentsManagedNote: "Applies immediately to direct CLI chat and coding runs.",
      agentsSwitchAccountBtn: "Switch Account",
      agentsSwitchingAccount: "Switching…",
      agentsAddAccountHintLabel: "Add another isolated account (CLI)",
      agentsSystemDefault: "System default",
      agentsDirectCliBadge: "Direct CLI",
      agentsOrcaHostBadge: "Orca host",
      agentsAccountSwitched: "Managed account switched; models refreshed.",
      agentsDefaultModelLabel: "Default model",
      agentsSetDefault: "Set default",
      agentsUseNow: "Use now",
      agentsApplyOrca: "Apply",
      agentsLoginCmdLabel: "Sign in via terminal",
      agentsOrcaAddLabel: "Add in Orca",
      agentsCopyBtn: "Copy",
      agentsCopied: "Copied command to clipboard.",
      agentsCopyFallback: "Copy manually: ",
      agentsReadyProfiles: "Ready profiles",
      agentsToastRefreshed: "Agent login status refreshed.",
      agentsToastSynced: "Synced logged-in agents to router.json.",
      agentsToastSelected: "Updated agent selection.",
      agentsNoModelsReady: "No unlocked models yet.",
      agentsSummaryLoggedIn: "logged in",
      agentsSummaryAvailable: "models ready",
      roleSwitchAria: "Composer execution role",
      roleChat: "Chat",
      roleCoding: "Coding Agent",
      codingWorkspaceLabel: "Workspace",
      codingWorkspacePlaceholder: "/path/to/project",
      codingModeHint: "Write-capable runs create a [1]/[2]/[3] HITL confirmation card.",
      codingComposerPlaceholder: "Describe the coding task to run in the workspace…",
      codingSend: "Run Code",
      codingRunning: "Submitting…",
      codingPlanTitle: "Coding Agent Dry-Run Plan",
      codingPlanClose: "Dismiss",
      codingPlanWorkspace: "Workspace",
      codingPlanRoute: "Agent / Model",
      codingPlanThinking: "Thinking",
      codingPlanCmd: "Command Preview",
      codingPlanReceipt: "Receipt v2",
      codingNeedsConfirmToast: "Coding run queued for confirmation #",
      codingDryRunToast: "Dry-run coding plan ready.",
      codingWorkspaceRequired: "Enter a coding workspace path first.",
      codingDoneToast: "Coding run finished.",
      groupOrch: "Orchestration",
      navItems: "Items Inbox",
      navOrch: "Worktrees & Workers",
      navAutomations: "Automations & Waits",
      viewItemsSubtitle: "6-state Items FSM with optimistic concurrency, close guard, and multi-question Needs you cards.",
      viewOrchSubtitle: "Managed git worktrees, 3-verdict liveness badges, delegation tree, and Agent Mail feed.",
      viewAutomationsSubtitle: "Cron/interval prechecks, event triggers, one-shot waits, watch-pr, and watch-workflow.",
      w1FilterAll: "All",
      w1NeedsYou: "Needs you",
      w1Working: "Working",
      w1Waiting: "Waiting",
      w1Planned: "Planned",
      w1Done: "Done",
      w1Canceled: "Canceled",
      w1CreateItem: "Create Item",
      w1ItemTitlePlaceholder: "New item title…",
      w1Recommended: "recommended",
      w1CustomAnswer: "Custom answer (optional)",
      w1SubmitAnswers: "Submit answers",
      w1MarkDone: "Done",
      w1MarkCancel: "Cancel",
      w1ForceClose: "Force close",
      w1ForceReasonPlaceholder: "Reason required for force close",
      w1VersionConflict: "Version conflict — refresh item before retrying.",
      w1Worktrees: "Managed Worktrees",
      w1Prune: "Prune stale",
      w1Workers: "Workers & Delegation Tree",
      w1StopWorker: "Stop",
      w1Live: "Live",
      w1Exited: "Exited",
      w1Unverifiable: "Unverifiable",
      w1MailFeed: "Agent Mail Feed",
      w1SendMail: "Send",
      w1MailToPlaceholder: "To (@all, @idle, bot:alpha)",
      w1MailSubjectPlaceholder: "Subject",
      w1MailBodyPlaceholder: "Body",
      w1WatchPr: "Watch PR",
      w1WatchPrPlaceholder: "owner/repo#42",
      w1WatchWorkflow: "Watch Workflow",
      w1WatchWorkflowPlaceholder: "github.com/owner/repo/actions/runs/1",
      w1TickNow: "Tick now",
      w1Pause: "Pause",
      w1Resume: "Resume",
      w1Remove: "Remove",
      w1Empty: "No records yet.",
      w1Dirty: "dirty",
      w1Clean: "clean",
      w1Depth: "depth",
      w2AcpBadge: "ACP",
      w2AutoSwitchBadge: "Auto-switch",
      w2CapsLabel: "Capabilities",
      w2CapFork: "fork",
      w2CapRewind: "rewind",
      w2CapCompact: "compact",
      w2CapResume: "resume",
      w2CapSteering: "steering",
      w2CooldownBadge: "Cooldown",
      w2ClearCooldownBtn: "Clear cooldown",
      w2CooldownCleared: "Account cooldown cleared.",
      w2OriginBoundBadge: "Origin-bound",
      w2AllowLocalLabel: "Allow local loopback endpoint",
      w2AllowLocalHint: "Permit 127.0.0.1 / localhost / ::1 for custom or local servers",
      w2JevBackendTitle: "JEV Backend & Safety Policy",
      w2JevBackendLabel: "Backend",
      w2JevModeLabel: "Runtime mode",
      w2JevBackendUrlLabel: "Backend URL",
      w2JevBackendModelLabel: "Model ID",
      w2JevApiKeyEnvLabel: "API key env var",
      w2JevEmbedUrlLabel: "Embed URL (bge-m3)",
      w2JevRerankerUrlLabel: "Reranker URL (bge-reranker)",
      w2JevReviewOnErrorLabel: "Review on error",
      w2JevReviewPass: "pass",
      w2JevReviewDeny: "deny",
      w2JevSaveBackendBtn: "Save backend",
      w2JevBackendSaved: "JEV backend configuration saved.",
      w2JevOpsTitle: "JEV Operation Traces (Receipt v2)",
      w2JevOpRouteSkills: "RouteSkills",
      w2JevOpPruneContext: "PruneContext",
      w2JevOpReview: "Review",
      w2JevNoOpTraces: "No traces recorded yet.",
      groupW3: "Sessions & Extensions",
      navSessions: "Sessions",
      navPlugins: "Plugins v2",
      navTools: "Tools & Skills",
      viewSessionsSubtitle: "Persistent multi-turn provider sessions with resume, fork, and pinned-invariant compaction.",
      viewPluginsSubtitle: "Content-addressed SHA-256 plugins, 4-tier execution ladder, kill-list, and 8 lifecycle hooks.",
      viewToolsSubtitle: "Per-bot provider selector, dynamic MCP bot tools with secret relay, and standalone skills.",
      w3StartSession: "Start Session",
      w3PromptPlaceholder: "Enter prompt…",
      w3SendTurn: "Send",
      w3Fork: "Fork",
      w3Compact: "Compact",
      w3Resume: "Resume",
      w3Stop: "Stop",
      w3Turns: "turns",
      w3Enable: "Enable",
      w3Disable: "Disable",
      w3Revoke: "Revoke",
      w3Remove: "Remove",
      w3NoSessions: "No persistent sessions yet.",
      w3NoPlugins: "No plugins installed yet.",
      w3NoTools: "No dynamic bot MCP tools configured.",
      w3NoSkills: "No standalone skills found.",
      w3ProviderTitle: "Per-Bot Provider Target",
      w3ProviderLabel: "Provider",
      w3ModelPlaceholder: "Optional model ID",
      w3SetProviderBtn: "Apply Provider",
      w3BotToolsTitle: "Dynamic Bot MCP Tools",
      w3ToolNamePlaceholder: "server-name",
      w3ToolUrlPlaceholder: "endpoint URL",
      w3AddToolBtn: "Add Tool",
      w3SkillsTitle: "Standalone Skills",
      w3SyncDryRunBtn: "Preview Sync",
      w3UnsyncBtn: "Unsync",
      w3Saved: "Updated.",
      w3ConfirmAgain: "Confirm?",
      w3DryRunActive: "Dry-run active",
      w3LiveMode: "Live mode",
      w3ExtensionsTitle: "Active Plugin Extensions",
      w3RefreshKilllist: "Refresh Kill-list",
      w3Reverify: "Re-verify",
      w3NoExtensions: "No active plugin extensions.",
      groupW4: "Connectors & UX",
      navConnectors: "Connectors",
      navWebhooks: "Webhooks",
      navSuggestions: "Suggestions",
      navMemory: "Memory & Chats",
      viewConnectorsSubtitle: "Standalone multi-plane connectors with auto skill binding, enforced Who-can-ask gate, and identity split.",
      viewWebhooksSubtitle: "Universal HMAC-SHA256 signed webhooks with monotonic epoch fencing. Secrets and URLs are never displayed.",
      viewSuggestionsSubtitle: "Code-enforced read-only Look-Around runner and actionable suggestion inbox.",
      viewMemorySubtitle: "Tool-free nightly memory tidy-up, 90-day undo history, per-person home chats, and sandboxed inline HTML visuals.",
      w4SecurityEnforced: "Enforced guardrails",
      w4SecurityPrompt: "Prompt-instructed guidelines",
      w4AddConnector: "Bind Connector",
      w4NoConnectors: "No standalone connectors configured.",
      w4SyncSkills: "Sync Skills",
      w4Remove: "Remove",
      w4Test: "Dry-run Test",
      w4SkillBound: "skill",
      w4CreateWebhook: "Create Webhook",
      w4NoWebhooks: "No webhooks registered.",
      w4WebhookNotice: "Webhook URLs and HMAC secret keys are withheld from normal views (one-time reveal only).",
      w4RevealOnce: "Reveal Once",
      w4RevealDone: "One-time secret (save now — hidden on reload):",
      w4Pause: "Pause",
      w4Resume: "Resume",
      w4Rotate: "Rotate Key",
      w4Delete: "Delete",
      w4CallsTitle: "Recent Webhook Calls",
      w4NoCalls: "No webhook calls recorded.",
      w4LookAroundTitle: "Read-Only Look-Around",
      w4RunLookAround: "Run Dry-Run Scan",
      w4SuggestionsTitle: "Suggestions Inbox",
      w4NoSuggestions: "No suggestions yet.",
      w4Accept: "Accept",
      w4Dismiss: "Dismiss",
      w4FocusLabel: "Focus",
      w4ChatsTitle: "Per-Person Home Chats",
      w4NewChat: "New Chat",
      w4NoChats: "No home chats yet.",
      w4TidyUpTitle: "Nightly Memory Tidy-Up (reply-only)",
      w4TidyUpDryRun: "Preview Tidy-Up",
      w4TidyCadenceLabel: "Cadence",
      w4TidyCadenceDaily: "Daily (03:00-08:00)",
      w4TidyCadenceWeekly: "Weekly (03:00-08:00)",
      w4TidyCadenceOff: "Off",
      w4HistoryTitle: "90-Day Undo History",
      w4NoHistory: "No memory history entries.",
      w4Undo: "Undo",
      w4RedactedNoUndo: "Secret-redacted (undo disabled)",
      w4JournalTitle: "Monthly Journal",
      w4VisualsTitle: "Inline HTML Visuals",
      w4NoVisuals: "No inline visuals saved for this bot.",
      w4Preview: "Preview",
      w4InlineVisualLabel: "Sandboxed visual",
      w4Saved: "Saved."
    },
    ko: {
      title: "jeo-bot — 제어 대시보드",
      authTitle: "Web UI 로그인",
      authSubtitle: "로컬 서버가 출력한 세션 토큰을 입력하세요. 인증은 HttpOnly SameSite=Strict 쿠키로 유지되며 브라우저 저장소에 저장되지 않습니다.",
      authTokenLabel: "UI 액세스 토큰",
      authTokenPlaceholder: "액세스 토큰 붙여넣기",
      authSubmit: "대시보드 열기",
      authSubmitting: "확인 중…",
      authErrEmpty: "액세스 토큰을 입력해 주세요.",
      authErr401: "토큰이 올바르지 않습니다 (401). 다시 확인해 주세요.",
      authErr429: "시도 횟수가 너무 많습니다 (429). 잠시 후 다시 시도해 주세요.",
      authErrGeneric: "인증 실패",
      groupBots: "봇 목록",
      groupWorkspace: "워크스페이스",
      groupEvolve: "자가진화 · JEV",
      navChat: "대화",
      navTasks: "작업·확인함",
      navSkills: "스킬 승인",
      navOntology: "지식·온톨로지",
      navJev: "JEV 라우팅·압축",
      navCua: "브라우저·CUA",
      viewTasksSubtitle: "모든 봇의 대기·실행·완료 및 승인 대기 작업을 한눈에 확인하고 필터링합니다.",
      viewSkillsSubtitle: "SHA-256 해시 검증 기반 소유자 HITL 승인, 은퇴 및 격리 스킬 복원 화면입니다.",
      viewOntologySubtitle: "kg.db 스키마 드리프트, 용량 한도, 불변성 위반 및 Ring-16 스냅샷을 관리합니다.",
      viewJevSubtitle: "실시간 System-1 라우팅, 서킷 브레이커, 벌크헤드 큐, Receipt v2 및 RTK 압축 절감량입니다.",
      viewCuaSubtitle: "기본 비활성 fail-closed 옵트인 게이트, 영수증 커버리지 및 거부 감사 기록입니다.",
      needsYou: "승인 대기",
      refresh: "새로고침",
      openNav: "내비게이션 열기",
      closeNav: "내비게이션 닫기",
      closeInspector: "상세 패널 닫기",
      inspectorTitle: "작업 상세",
      labelMode: "모드",
      labelThinking: "사고",
      groupProfiles: "라우터 프로필",
      groupAgents: "OAuth 모델 [OAuth]",
      groupApiModels: "API · 로컬 모델 [API/로컬]",
      groupRoutes: "설정된 라우트",
      groupPresets: "기본 프리셋",
      groupCurrent: "현재 모드",
      customPinnedOption: "사용자 지정 pinned…",
      apply: "적용",
      cancel: "취소",
      cancelling: "취소 중…",
      confirmAction: "확인",
      customPinnedPlaceholder: "provider/model",
      customPinnedInvalid: "올바른 provider/model 형식을 입력하세요 (예: openai/gpt-4.1).",
      execLive: "LIVE",
      execDryRun: "DRY-RUN",
      execObserver: "OBSERVER",
      execInFlight: "실행 중",
      sseConnecting: "연결 중",
      sseLive: "실시간",
      sseReconnecting: "재연결 중",
      sseDisconnected: "연결 끊김",
      sseAuth: "인증 필요",
      langToggle: "EN",
      themeToLight: "라이트",
      themeToDark: "다크",
      signOut: "로그아웃",
      summaryAccess: "권한",
      summaryRoute: "라우트",
      summaryThinking: "사고",
      summaryMemory: "메모리",
      summaryRouter: "라우터",
      botPaused: "일시정지",
      botCore: "핵심",
      botRecall: "회상",
      searchPlaceholder: "작업, #id, @bot 검색…",
      filterAll: "전체",
      filterNeedsConfirm: "승인 대기",
      filterRunning: "실행 중",
      filterQueued: "대기",
      filterDone: "완료",
      filterFailed: "실패",
      filterCancelled: "취소됨",
      filterBot: "현재 봇",
      emptyTasks: "현재 필터 또는 검색 조건에 맞는 작업이 없습니다.",
      needsConfirmTitle: "승인 대기 — 결정 필요",
      needsConfirmHint: "선택지를 고르세요 (CLI tasks confirm과 동일한 1부터 시작하는 번호):",
      confirming: "전송 중…",
      viewDetail: "상세",
      replyTurn: "이어가기",
      parentContinuing: "이전 턴에서 이어감 #",
      parentClearAria: "상위 작업 연결 해제하고 새 턴 시작",
      threadResetHint: "표시 기준: #",
      threadEmpty: "아직 대화 기록이 없습니다. 아래에서 프롬프트를 보내 시작하세요.",
      threadCountSuffix: "턴",
      youLabel: "나",
      statusQueued: "대기",
      statusRunning: "실행 중",
      statusNeedsConfirm: "승인 대기",
      statusDone: "완료",
      statusFailed: "실패",
      statusCancelled: "취소됨",
      waitingQueued: "실행 대기 중…",
      waitingRunning: "처리 중…",
      waitingStagePrefix: "단계: ",
      composerPlaceholder: "활성 봇에게 프롬프트를 입력하세요…",
      dryRunLabel: "드라이런",
      dryRunForced: "드라이런 (서버 고정)",
      requireConfirmLabel: "승인 요청 포함",
      composerHint: "Enter 전송 · Shift+Enter 줄바꿈",
      resetChat: "/new 초기화",
      send: "전송",
      sending: "전송 중…",
      untitledTask: "(제목 없음)",
      detailEmpty: "작업이나 턴에서 상세 버튼을 누르면 메타데이터, 결과, 이벤트 타임라인이 표시됩니다.",
      detailNoEvents: "기록된 이벤트가 아직 없습니다.",
      fieldMode: "모드",
      fieldDryRun: "드라이런",
      fieldRoute: "Provider / Model",
      fieldRouteSummary: "라우트 요약",
      fieldReqThinking: "요청 사고 수준",
      fieldEffThinking: "적용 사고 수준",
      fieldStage: "단계",
      fieldFallbacks: "폴백 횟수",
      fieldLatency: "지연 시간",
      fieldParent: "상위 태스크",
      fieldCreated: "생성",
      fieldStarted: "시작",
      fieldFinished: "종료",
      fieldUpdated: "갱신",
      secThinkingNote: "사고 수준 메모",
      secConfirm: "승인 정보",
      secPrompt: "프롬프트",
      secResult: "실행 결과",
      secError: "오류",
      secEvents: "이벤트 타임라인",
      choiceSelected: "선택됨",
      yes: "예",
      no: "아니오",
      toastTaskCreated: "작업 등록 완료 #",
      toastTaskCancelled: "작업 취소 완료 #",
      toastConfirmSent: "승인 선택 전송 #",
      toastConfigUpdated: "봇 설정이 업데이트되었습니다.",
      toastChatReset: "대화 스레드 초기화 기준 #",
      toastNeedsConfirm: "승인이 필요한 작업 #",
      toastSignedOut: "로그아웃되었습니다.",
      toastNoBot: "먼저 봇을 선택해 주세요.",
      toastEmptyPrompt: "프롬프트를 입력해 주세요.",
      toastLoadFailed: "요청 실패",
      toastNoPending: "현재 승인 대기 항목이 없습니다.",
      networkError: "네트워크 오류 — 서버에 연결할 수 없습니다",
      thinkingInheritPrefix: "기본값 (",
      reasonCancelledUi: "Web UI에서 취소됨",
      evolveEmpty: "아직 기록된 자가진화 텔레메트리가 없습니다.",
      evolveNoSkills: "승인 대기 또는 격리된 스킬이 없습니다.",
      evolveNoAllSkills: "이 봇에 등록된 스킬이 아직 없습니다.",
      evolveNoSnapshots: "온톨로지 스냅샷이 아직 없습니다.",
      evolveNoDecisions: "최근 프로세스 내 JEV 결정 기록이 아직 없습니다.",
      evolveNoReceipts: "Receipt v2 감사 기록이 아직 없습니다.",
      evolveNoDenials: "CUA 거부 기록이 없습니다.",
      evolveDriftHalted: "드리프트 중단됨 — 자동 승격이 일시정지되었습니다. 위반 사항을 확인하고 필요 시 롤백하세요.",
      evolveOwnerConfirm: "소유자로서 직접 확인함 (HITL)",
      evolveOwnerConfirmRequired: "먼저 소유자 확인 체크박스를 선택하세요.",
      evolveApprove: "승인",
      evolveReject: "거절",
      evolveDefer: "보류",
      evolveRestore: "복원",
      evolveRollback: "롤백",
      evolveRollbackPromptPrefix: "정말 v",
      inlineConfirmMorePrefix: "외 ",
      inlineConfirmMoreSuffix: "건 승인 대기 → 작업함",
      evolveRollbackPromptSuffix: " 스냅샷으로 롤백할까요? 이 스냅샷에 없는 타입·술어는 비활성화됩니다.",
      evolvePending: "승인 대기 카드",
      evolveQuarantined: "격리 복원 대상",
      evolveAllSkills: "등록된 스킬 목록",
      evolveActiveSuffix: "활성",
      evolveTypes: "타입",
      evolvePredicates: "술어",
      evolveEntities: "엔티티",
      evolveEdges: "엣지",
      evolveDrift: "드리프트 점수",
      evolveDriftThreshold: "임계치",
      evolveKgSize: "kg.db 용량",
      evolveViolations: "불변성 위반",
      evolveSnapshots: "Ring-16 스냅샷",
      evolveMode: "JEV 모드",
      evolveBulkhead: "벌크헤드",
      evolveBulkheadBusy: "실행 중",
      evolveBulkheadIdle: "유휴",
      evolveBulkheadQueue: "대기",
      evolveCache: "캐시",
      evolveBreakers: "서킷 브레이커",
      evolveNoBreakers: "실시간 브레이커 상태가 아직 없습니다 (프로세스 내 첫 JEV 호출 후 표시).",
      evolveBreakerErrs: "오류",
      evolveRtkSaved: "RTK 절감",
      evolveRtkRuns: "회 압축",
      evolveRtkTokens: "추정 토큰",
      evolveRtkOrig: "원본",
      evolveRtkComp: "압축 후",
      evolveP2Eval: "유휴 P2 평가",
      evolveP2Ok: "완료",
      evolveP2Yield: "양보",
      evolveP2Def: "보류",
      evolveRecentDecisions: "최근 라우팅 결정",
      evolveReceipts: "Receipt v2 감사",
      evolveShadow: "섀도우 비교",
      evolveColOp: "연산",
      evolveColLane: "레인",
      evolveColBackend: "백엔드",
      evolveColVerdict: "판정",
      evolveColLatency: "지연",
      evolveColReceipt: "영수증",
      evolveColSkill: "스킬",
      evolveColState: "상태",
      evolveColOrigin: "출처",
      evolveColRev: "리비전",
      evolveColScore: "점수",
      evolveCuaEnabled: "옵트인 상태",
      evolveCuaDisabledHero: "비활성 (옵트인 필수)",
      evolveCuaDisabledDesc: "cua.enabled = true를 명시하기 전까지 브라우저 및 OS GUI 실행은 fail-closed로 차단됩니다. 이 빌드에는 외부 GUI 드라이버가 포함되지 않습니다.",
      evolveCuaEnabledHero: "활성 (정책 게이트 적용)",
      evolveCuaEnabledDesc: "모든 액션은 위험 정책, LoopGuard 및 JEV Receipt v2 감사를 거칩니다.",
      evolveCuaDisabled: "비활성",
      evolveCuaEnabledBadge: "활성",
      evolveCuaCoverage: "영수증 커버리지",
      evolveCuaAllowed: "허용",
      evolveCuaDenied: "거부",
      evolveCuaConfirm: "승인 필요",
      evolveCuaLimits: "가드레일",
      evolveDenials: "최근 거부 기록",
      evolveCuaAllReceipts: "최근 게이트 영수증",
      evolveLintFindings: "린트 검출",
      evolveGrace: "격리 유예",
      evolveEvalD3: "D3 Stage-2 보존율",
      evolveEvalRubric: "루브릭 점수",
      evolveEvalDelta: "비교 델타",
      evolveEvalPass: "통과",
      evolveEvalFail: "실패",
      evolveHashSha: "SHA-256",
      evolveHashReceipt: "영수증",
      evolveHashMismatch: "디스크 해시 불일치",
      evolveHashExpand: "클릭하여 전체 해시 펼치기/접기",
      evolveToastSkillDone: "스킬 결정 완료: ",
      evolveToastRestored: "격리 스킬 복원 완료: ",
      evolveToastRollback: "온톨로지 롤백 완료 v",
      evolveRattleNote: "rattleCompilerExecuted: false (macOS arm64 정적 패리티 검사만 수행)",
      agentsSectionTitle: "OAuth 및 API 프로바이더 · 모델",
      agentsSectionSubtitle: "OAuth CLI 세션과 API/로컬 프로바이더(0600 자격증명 볼트 또는 환경 변수)를 통합 관리합니다. API 키 원문은 응답에 노출되거나 브라우저 저장소에 저장되지 않습니다.",
      agentsRefreshBtn: "프로바이더 새로고침",
      agentsSyncBtn: "라우터 동기화",
      agentsRefreshing: "확인 중…",
      agentsSyncing: "동기화 중…",
      agentsLoading: "OAuth CLI 세션과 API 프로바이더를 확인하는 중…",
      agentsEmpty: "표시할 CLI 에이전트 상태가 없습니다.",
      providersOauthSubhead: "OAuth CLI 프로바이더",
      providersApiSubhead: "API · 로컬 프로바이더",
      providersOauthBadge: "OAuth",
      providersApiBadge: "API",
      providersLocalBadge: "로컬",
      providersConfigured: "설정됨",
      providersStoredKeyBadge: "저장된 키 (0600)",
      providersEnvReadyBadge: "환경 변수 준비",
      providersNotConfigured: "미설정",
      providersSummaryOauth: "OAuth 준비",
      providersSummaryApi: "API/로컬 준비",
      providersAuthSourceLabel: "인증 방식",
      providersAuthStoredKey: "저장된 API 키 (0600 볼트)",
      providersAuthEnvVar: "환경 변수 이름",
      providersAuthLocal: "로컬 루프백 (키 없음)",
      providersApiKeyLabel: "API 키 (마스킹 · 재노출 안 됨)",
      providersApiKeyPlaceholder: "안전하게 저장할 API 키 입력…",
      providersApiKeyReplacePlaceholder: "키가 저장됨 — 교체하려면 새 키 입력…",
      providersEnvVarLabel: "환경 변수 이름",
      providersModelLabel: "모델 ID (추천 또는 직접 입력)",
      providersModelCustomPlaceholder: "커스텀 모델 ID…",
      providersBaseUrlLabel: "기본 URL (선택 · SSRF 검증)",
      providersSaveBtn: "저장",
      providersUseBotBtn: "봇에 적용",
      providersSetPrimaryBtn: "기본 라우트",
      providersRemoveBtn: "제거",
      providersSaving: "저장 중…",
      providersRemoving: "제거 중…",
      providersToastSaved: "프로바이더 설정 저장 완료: ",
      providersToastRemoved: "프로바이더 설정 제거 완료: ",
      providersToastSelected: "프로바이더/모델 선택 완료: ",
      providersKeyRequired: "API 키를 입력하거나 환경 변수 모드로 전환하세요.",
      providersVaultErrorTitle: "자격 증명 저장소 오류",
      providersVaultErrorHint: "~/.jeo-bot/credentials.json 파일을 복구하거나 교체한 뒤 새로고침을 누르세요. 아래 OAuth CLI 에이전트는 계속 사용할 수 있습니다.",
      providersVaultErrorBadge: "저장소 오류",
      agentsLoggedIn: "로그인됨",
      agentsSignedOut: "로그아웃됨",
      agentsNotInstalled: "미설치",
      agentsModelsCount: "모델",
      agentsDiscoveredTag: "탐색됨",
      agentsCatalogTag: "카탈로그",
      agentsLockedCount: "잠김",
      agentsOrcaReady: "Orca 브릿지",
      agentsOrcaOffline: "Orca 오프라인",
      agentsOrcaAccountLabel: "Orca 계정",
      agentsOrcaNote: "Orca 계정 선택은 Orca 실행에만 적용됩니다. 직접 CLI 실행은 CLI 로그인이 필요합니다.",
      agentsManagedAccountLabel: "jeo-bot 관리 계정",
      agentsManagedNote: "직접 CLI 대화 및 코딩 실행에 즉시 적용됩니다.",
      agentsSwitchAccountBtn: "계정 전환",
      agentsSwitchingAccount: "전환 중…",
      agentsAddAccountHintLabel: "격리된 계정 추가 (CLI)",
      agentsSystemDefault: "시스템 기본값",
      agentsDirectCliBadge: "직접 CLI",
      agentsOrcaHostBadge: "Orca 호스트",
      agentsAccountSwitched: "관리 계정을 전환하고 모델 목록을 새로고침했습니다.",
      agentsDefaultModelLabel: "기본 모델",
      agentsSetDefault: "기본 지정",
      agentsUseNow: "바로 사용",
      agentsApplyOrca: "적용",
      agentsLoginCmdLabel: "터미널 로그인 명령",
      agentsOrcaAddLabel: "Orca 계정 추가",
      agentsCopyBtn: "복사",
      agentsCopied: "명령을 클립보드에 복사했습니다.",
      agentsCopyFallback: "직접 복사하세요: ",
      agentsReadyProfiles: "사용 가능 프로필",
      agentsToastRefreshed: "에이전트 로그인 상태를 새로고침했습니다.",
      agentsToastSynced: "로그인된 에이전트를 router.json에 동기화했습니다.",
      agentsToastSelected: "에이전트 선택을 업데이트했습니다.",
      agentsNoModelsReady: "사용 가능한 모델이 아직 없습니다.",
      agentsSummaryLoggedIn: "로그인됨",
      agentsSummaryAvailable: "모델 준비됨",
      roleSwitchAria: "입력기 실행 역할",
      roleChat: "대화",
      roleCoding: "코딩 에이전트",
      codingWorkspaceLabel: "워크스페이스",
      codingWorkspacePlaceholder: "/path/to/project",
      codingModeHint: "쓰기 가능 코딩 실행은 [1]/[2]/[3] HITL 승인 카드를 생성합니다.",
      codingComposerPlaceholder: "워크스페이스에서 실행할 코딩 작업을 입력하세요…",
      codingSend: "코드 실행",
      codingRunning: "전송 중…",
      codingPlanTitle: "코딩 에이전트 드라이런 계획",
      codingPlanClose: "닫기",
      codingPlanWorkspace: "워크스페이스",
      codingPlanRoute: "에이전트 / 모델",
      codingPlanThinking: "사고",
      codingPlanCmd: "명령 미리보기",
      codingPlanReceipt: "Receipt v2",
      codingNeedsConfirmToast: "승인 대기 코딩 작업 등록 #",
      codingDryRunToast: "드라이런 코딩 계획이 준비되었습니다.",
      codingWorkspaceRequired: "코딩 워크스페이스 경로를 먼저 입력하세요.",
      codingDoneToast: "코딩 작업이 완료되었습니다.",
      groupOrch: "오케스트레이션",
      navItems: "아이템 수신함",
      navOrch: "워크트리·워커",
      navAutomations: "자동화·대기",
      viewItemsSubtitle: "6상태 Items FSM, 낙관적 동시성, 종료 가드 및 다중 질문 승인 카드입니다.",
      viewOrchSubtitle: "관리형 Git 워크트리, 3-판정 생존성 배지, 위임 트리 및 Agent Mail 피드입니다.",
      viewAutomationsSubtitle: "크론/인터벌 선검사, 이벤트 트리거, 원샷 대기, PR/워크플로 감시입니다.",
      w1FilterAll: "전체",
      w1NeedsYou: "승인 필요",
      w1Working: "진행 중",
      w1Waiting: "대기 중",
      w1Planned: "계획됨",
      w1Done: "완료",
      w1Canceled: "취소됨",
      w1CreateItem: "아이템 생성",
      w1ItemTitlePlaceholder: "새 아이템 제목…",
      w1Recommended: "권장",
      w1CustomAnswer: "직접 입력 답변 (선택)",
      w1SubmitAnswers: "답변 제출",
      w1MarkDone: "완료",
      w1MarkCancel: "취소",
      w1ForceClose: "강제 종료",
      w1ForceReasonPlaceholder: "강제 종료 사유 입력 필수",
      w1VersionConflict: "버전 충돌 — 새로고침 후 다시 시도하세요.",
      w1Worktrees: "관리형 워크트리",
      w1Prune: "정리(Prune)",
      w1Workers: "워커 및 위임 트리",
      w1StopWorker: "중지",
      w1Live: "실행 중(Live)",
      w1Exited: "종료됨(Exited)",
      w1Unverifiable: "확인 불가(Unverifiable)",
      w1MailFeed: "Agent Mail 피드",
      w1SendMail: "전송",
      w1MailToPlaceholder: "대상 (@all, @idle, bot:alpha)",
      w1MailSubjectPlaceholder: "제목",
      w1MailBodyPlaceholder: "내용",
      w1WatchPr: "PR 감시",
      w1WatchPrPlaceholder: "owner/repo#42",
      w1WatchWorkflow: "워크플로 감시",
      w1WatchWorkflowPlaceholder: "github.com/owner/repo/actions/runs/1",
      w1TickNow: "즉시 실행",
      w1Pause: "일시정지",
      w1Resume: "재개",
      w1Remove: "삭제",
      w1Empty: "기록이 없습니다.",
      w1Dirty: "변경됨",
      w1Clean: "깨끗함",
      w1Depth: "깊이",
      w2AcpBadge: "ACP",
      w2AutoSwitchBadge: "자동 전환",
      w2CapsLabel: "지원 기능",
      w2CapFork: "분기",
      w2CapRewind: "되감기",
      w2CapCompact: "압축",
      w2CapResume: "재개",
      w2CapSteering: "실행 중 지시",
      w2CooldownBadge: "쿨다운",
      w2ClearCooldownBtn: "쿨다운 해제",
      w2CooldownCleared: "계정 쿨다운이 해제되었습니다.",
      w2OriginBoundBadge: "오리진 고정",
      w2AllowLocalLabel: "로컬 루프백 엔드포인트 허용",
      w2AllowLocalHint: "로컬/커스텀 서버에서 127.0.0.1 / localhost / ::1 허용",
      w2JevBackendTitle: "JEV 백엔드 및 안전 정책",
      w2JevBackendLabel: "백엔드",
      w2JevModeLabel: "실행 모드",
      w2JevBackendUrlLabel: "백엔드 URL",
      w2JevBackendModelLabel: "모델 ID",
      w2JevApiKeyEnvLabel: "API 키 환경 변수",
      w2JevEmbedUrlLabel: "임베딩 URL (bge-m3)",
      w2JevRerankerUrlLabel: "리랭커 URL (bge-reranker)",
      w2JevReviewOnErrorLabel: "검토 오류 시 처리",
      w2JevReviewPass: "통과(pass)",
      w2JevReviewDeny: "차단(deny)",
      w2JevSaveBackendBtn: "백엔드 저장",
      w2JevBackendSaved: "JEV 백엔드 설정이 저장되었습니다.",
      w2JevOpsTitle: "JEV 작업 추적 (Receipt v2)",
      w2JevOpRouteSkills: "RouteSkills",
      w2JevOpPruneContext: "PruneContext",
      w2JevOpReview: "Review",
      w2JevNoOpTraces: "아직 기록된 추적이 없습니다.",
      groupW3: "세션·확장",
      navSessions: "세션",
      navPlugins: "플러그인 v2",
      navTools: "도구·스킬",
      viewSessionsSubtitle: "재개·포크·고정 불변조건 압축을 지원하는 지속형 멀티턴 프로바이더 세션.",
      viewPluginsSubtitle: "SHA-256 콘텐츠 주소 플러그인, 4단계 실행 사다리, kill-list 및 8개 라이프사이클 훅.",
      viewToolsSubtitle: "봇별 프로바이더 선택기, 시크릿 릴레이 기반 동적 MCP 도구 및 독립형 스킬.",
      w3StartSession: "세션 시작",
      w3PromptPlaceholder: "프롬프트 입력…",
      w3SendTurn: "전송",
      w3Fork: "포크",
      w3Compact: "압축",
      w3Resume: "재개",
      w3Stop: "중지",
      w3Turns: "턴",
      w3Enable: "활성화",
      w3Disable: "비활성화",
      w3Revoke: "폐기",
      w3Remove: "제거",
      w3NoSessions: "아직 생성된 지속형 세션이 없습니다.",
      w3NoPlugins: "설치된 플러그인이 없습니다.",
      w3NoTools: "설정된 동적 봇 MCP 도구가 없습니다.",
      w3NoSkills: "독립형 스킬이 없습니다.",
      w3ProviderTitle: "봇별 프로바이더 지정",
      w3ProviderLabel: "프로바이더",
      w3ModelPlaceholder: "선택 사항 모델 ID",
      w3SetProviderBtn: "프로바이더 적용",
      w3BotToolsTitle: "동적 봇 MCP 도구",
      w3ToolNamePlaceholder: "서버 이름",
      w3ToolUrlPlaceholder: "엔드포인트 URL",
      w3AddToolBtn: "도구 추가",
      w3SkillsTitle: "독립형 스킬",
      w3SyncDryRunBtn: "동기화 미리보기",
      w3UnsyncBtn: "동기화 해제",
      w3Saved: "업데이트되었습니다.",
      w3ConfirmAgain: "확인?",
      w3DryRunActive: "드라이런 활성",
      w3LiveMode: "실행 모드",
      w3ExtensionsTitle: "활성 플러그인 확장 포인트",
      w3RefreshKilllist: "킬리스트 갱신",
      w3Reverify: "재검증",
      w3NoExtensions: "활성 플러그인 확장 포인트가 없습니다.",
      groupW4: "커넥터·UX",
      navConnectors: "커넥터",
      navWebhooks: "웹훅",
      navSuggestions: "제안",
      navMemory: "기억·대화방",
      viewConnectorsSubtitle: "자동 스킬 바인딩, 강제 질문 권한 게이트, 정체성 분리를 지원하는 독립형 커넥터.",
      viewWebhooksSubtitle: "단조 증가 에포크 펜싱을 적용한 범용 HMAC-SHA256 서명 웹훅. 시크릿·URL은 표시되지 않습니다.",
      viewSuggestionsSubtitle: "코드 강제 읽기 전용 둘러보기 실행기 및 제안 수신함.",
      viewMemorySubtitle: "도구 없는 야간 기억 정리, 90일 되돌리기 이력, 개인별 홈 대화방 및 샌드박스 인라인 시각화.",
      w4SecurityEnforced: "강제 가드레일",
      w4SecurityPrompt: "프롬프트 지침",
      w4AddConnector: "커넥터 연결",
      w4NoConnectors: "설정된 독립형 커넥터가 없습니다.",
      w4SyncSkills: "스킬 동기화",
      w4Remove: "제거",
      w4Test: "드라이런 테스트",
      w4SkillBound: "스킬",
      w4CreateWebhook: "웹훅 생성",
      w4NoWebhooks: "등록된 웹훅이 없습니다.",
      w4WebhookNotice: "웹훅 URL과 HMAC 시크릿 키는 일반 화면에서 비공개입니다 (1회 조회 전용).",
      w4RevealOnce: "1회 보기",
      w4RevealDone: "1회용 시크릿 (지금 저장하세요 — 새로고침 시 사라짐):",
      w4Pause: "일시중지",
      w4Resume: "재개",
      w4Rotate: "키 순환",
      w4Delete: "삭제",
      w4CallsTitle: "최근 웹훅 호출",
      w4NoCalls: "기록된 웹훅 호출이 없습니다.",
      w4LookAroundTitle: "읽기 전용 둘러보기",
      w4RunLookAround: "드라이런 스캔",
      w4SuggestionsTitle: "제안 수신함",
      w4NoSuggestions: "아직 제안이 없습니다.",
      w4Accept: "수락",
      w4Dismiss: "닫기",
      w4FocusLabel: "집중 대상",
      w4ChatsTitle: "개인별 홈 대화방",
      w4NewChat: "새 대화방",
      w4NoChats: "홈 대화방이 없습니다.",
      w4TidyUpTitle: "야간 기억 정리 (응답 전용)",
      w4TidyUpDryRun: "정리 미리보기",
      w4TidyCadenceLabel: "실행 주기",
      w4TidyCadenceDaily: "매일 (03:00-08:00)",
      w4TidyCadenceWeekly: "매주 (03:00-08:00)",
      w4TidyCadenceOff: "끔",
      w4HistoryTitle: "90일 되돌리기 이력",
      w4NoHistory: "기억 변경 이력이 없습니다.",
      w4Undo: "되돌리기",
      w4RedactedNoUndo: "시크릿 마스킹됨 (되돌리기 불가)",
      w4JournalTitle: "월별 저널",
      w4VisualsTitle: "인라인 HTML 시각화",
      w4NoVisuals: "저장된 인라인 시각화가 없습니다.",
      w4Preview: "미리보기",
      w4InlineVisualLabel: "샌드박스 시각화",
      w4Saved: "저장되었습니다."
    }
  };

  const state = {
    lang: "en",
    theme: "dark",
    themeExplicit: false,
    authenticated: false,
    csrfToken: "",
    bots: [],
    activeBot: null,
    selectedBot: "",
    tasksById: new Map(),
    taskEventsById: new Map(),
    counts: { queued: 0, running: 0, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 },
    router: { configured: false, strategy: "", default_profile: "", default_thinking: "", route_count: 0, routes: [] },
    agents: null,
    agentsBusy: false,
    apiProviders: [],
    providersBusy: false,
    providersVaultError: null,
    providerDrafts: Object.create(null),
    composerRole: "chat",
    lastCodingPlan: null,
    executor: { enabled: false, dry_run: false, in_flight: 0 },
    evolve: null,
    evolveFetchSeq: 0,
    evolveOwnerChecks: new Map(),
    evolveBusy: new Set(),
    expandedHashes: new Set(),
    pendingRollbackConfirmKey: null,
    thinkingLevels: DEFAULT_THINKING.slice(),
    profiles: DEFAULT_PROFILES.slice(),
    schemaVersion: 6,
    latestEventId: 0,
    items: [],
    itemCounts: { total: 0, planned: 0, working: 0, waiting: 0, needs_you: 0, done: 0, canceled: 0 },
    itemDetailsById: new Map(),
    itemFilter: "all",
    itemErrorsById: new Map(),
    itemBlockedCloseById: new Map(),
    worktrees: [],
    workers: [],
    agentMail: [],
    mailDraft: { to: "@all", subject: "", body: "" },
    automations: [],
    sessions: [],
    plugins: [],
    pluginExtensions: null,
    botTools: [],
    standaloneSkills: [],
    w3ConfirmKey: null,
    connectors: [],
    connectorStatus: null,
    webhooks: [],
    webhookCalls: [],
    lookAround: null,
    suggestions: [],
    memoryHistory: [],
    memoryJournal: "",
    memoryTidyCadence: "night",
    homeChats: [],
    inlineVisuals: [],
    inlineVisualPreview: null,
    inlineVisualCache: new Map(),
    activeView: "chat",
    filter: "all",
    searchQuery: "",
    selectedTaskId: null,
    inspectorOpen: false,
    drawerOpen: false,
    replyParentId: null,
    parentCleared: false,
    parentClearedAfterId: 0,
    lastWasNarrowMobile: window.innerWidth <= 680,
    pendingConfirm: new Set(),
    pendingCancel: new Set(),
    notifiedConfirmIds: new Set(),
    composerBusy: false,
    pendingConfigPromise: Promise.resolve(),
    pendingConfigCount: 0,
    customPinnedOpen: false,
    sseSource: null,
    sseStatus: "disconnected",
    sseAttempt: 0,
    sseRetryTimer: null,
    sseProbing: false,
    modeSelectSig: "",
    thinkingSelectSig: ""
  };

  const dom = {
    toastContainer: document.getElementById("toast-container"),
    appShell: document.getElementById("app-shell"),
    mainColumn: document.getElementById("main-column"),
    authOverlay: document.getElementById("auth-overlay"),
    authLogoSlot: document.getElementById("auth-logo-slot"),
    authTitle: document.getElementById("auth-title"),
    authSubtitle: document.getElementById("auth-subtitle"),
    authForm: document.getElementById("auth-form"),
    authTokenLabel: document.getElementById("auth-token-label"),
    authTokenInput: document.getElementById("auth-token-input"),
    authError: document.getElementById("auth-error"),
    authSubmitBtn: document.getElementById("auth-submit-btn"),
    sidebarBackdrop: document.getElementById("sidebar-backdrop"),
    navSidebar: document.getElementById("nav-sidebar"),
    brandLogoSlot: document.getElementById("brand-logo-slot"),
    executorBadge: document.getElementById("executor-badge"),
    sidebarCloseBtn: document.getElementById("sidebar-close-btn"),
    labelBotsGroup: document.getElementById("label-bots-group"),
    botsCountPill: document.getElementById("bots-count-pill"),
    botSwitcher: document.getElementById("bot-switcher"),
    navGroupWorkspaceLabel: document.getElementById("nav-group-workspace-label"),
    navGroupEvolveLabel: document.getElementById("nav-group-evolve-label"),
    navChat: document.getElementById("nav-chat"),
    navChatLabel: document.getElementById("nav-chat-label"),
    navTasks: document.getElementById("nav-tasks"),
    navTasksLabel: document.getElementById("nav-tasks-label"),
    navTasksBadge: document.getElementById("nav-tasks-badge"),
    navSkills: document.getElementById("nav-skills"),
    navSkillsLabel: document.getElementById("nav-skills-label"),
    navSkillsBadge: document.getElementById("nav-skills-badge"),
    navOntology: document.getElementById("nav-ontology"),
    navOntologyLabel: document.getElementById("nav-ontology-label"),
    navOntologyBadge: document.getElementById("nav-ontology-badge"),
    navJev: document.getElementById("nav-jev"),
    navJevLabel: document.getElementById("nav-jev-label"),
    navJevBadge: document.getElementById("nav-jev-badge"),
    navCua: document.getElementById("nav-cua"),
    navCuaLabel: document.getElementById("nav-cua-label"),
    navCuaBadge: document.getElementById("nav-cua-badge"),
    navGroupOrchLabel: document.getElementById("nav-group-orch-label"),
    navItems: document.getElementById("nav-items"),
    navItemsLabel: document.getElementById("nav-items-label"),
    navItemsBadge: document.getElementById("nav-items-badge"),
    navOrch: document.getElementById("nav-orch"),
    navOrchLabel: document.getElementById("nav-orch-label"),
    navOrchBadge: document.getElementById("nav-orch-badge"),
    navAutomations: document.getElementById("nav-automations"),
    navAutomationsLabel: document.getElementById("nav-automations-label"),
    navAutomationsBadge: document.getElementById("nav-automations-badge"),
    navGroupW3Label: document.getElementById("nav-group-w3-label"),
    navSessions: document.getElementById("nav-sessions"),
    navSessionsLabel: document.getElementById("nav-sessions-label"),
    navSessionsBadge: document.getElementById("nav-sessions-badge"),
    navPlugins: document.getElementById("nav-plugins"),
    navPluginsLabel: document.getElementById("nav-plugins-label"),
    navPluginsBadge: document.getElementById("nav-plugins-badge"),
    navTools: document.getElementById("nav-tools"),
    navToolsLabel: document.getElementById("nav-tools-label"),
    navToolsBadge: document.getElementById("nav-tools-badge"),
    viewSessions: document.getElementById("view-sessions"),
    sessionsViewTitle: document.getElementById("sessions-view-title"),
    sessionsViewSubtitle: document.getElementById("sessions-view-subtitle"),
    sessionsTotalPill: document.getElementById("sessions-total-pill"),
    sessionsContent: document.getElementById("sessions-content"),
    viewPlugins: document.getElementById("view-plugins"),
    pluginsViewTitle: document.getElementById("plugins-view-title"),
    pluginsViewSubtitle: document.getElementById("plugins-view-subtitle"),
    pluginsTotalPill: document.getElementById("plugins-total-pill"),
    pluginsContent: document.getElementById("plugins-content"),
    viewTools: document.getElementById("view-tools"),
    toolsViewTitle: document.getElementById("tools-view-title"),
    toolsViewSubtitle: document.getElementById("tools-view-subtitle"),
    toolsTotalPill: document.getElementById("tools-total-pill"),
    toolsContent: document.getElementById("tools-content"),
    navGroupW4Label: document.getElementById("nav-group-w4-label"),
    navConnectors: document.getElementById("nav-connectors"),
    navConnectorsLabel: document.getElementById("nav-connectors-label"),
    navConnectorsBadge: document.getElementById("nav-connectors-badge"),
    navWebhooks: document.getElementById("nav-webhooks"),
    navWebhooksLabel: document.getElementById("nav-webhooks-label"),
    navWebhooksBadge: document.getElementById("nav-webhooks-badge"),
    navSuggestions: document.getElementById("nav-suggestions"),
    navSuggestionsLabel: document.getElementById("nav-suggestions-label"),
    navSuggestionsBadge: document.getElementById("nav-suggestions-badge"),
    navMemory: document.getElementById("nav-memory"),
    navMemoryLabel: document.getElementById("nav-memory-label"),
    navMemoryBadge: document.getElementById("nav-memory-badge"),
    viewConnectors: document.getElementById("view-connectors"),
    connectorsViewTitle: document.getElementById("connectors-view-title"),
    connectorsViewSubtitle: document.getElementById("connectors-view-subtitle"),
    connectorsTotalPill: document.getElementById("connectors-total-pill"),
    connectorsContent: document.getElementById("connectors-content"),
    viewWebhooks: document.getElementById("view-webhooks"),
    webhooksViewTitle: document.getElementById("webhooks-view-title"),
    webhooksViewSubtitle: document.getElementById("webhooks-view-subtitle"),
    webhooksTotalPill: document.getElementById("webhooks-total-pill"),
    webhooksContent: document.getElementById("webhooks-content"),
    viewSuggestions: document.getElementById("view-suggestions"),
    suggestionsViewTitle: document.getElementById("suggestions-view-title"),
    suggestionsViewSubtitle: document.getElementById("suggestions-view-subtitle"),
    suggestionsTotalPill: document.getElementById("suggestions-total-pill"),
    suggestionsContent: document.getElementById("suggestions-content"),
    viewMemory: document.getElementById("view-memory"),
    memoryViewTitle: document.getElementById("memory-view-title"),
    memoryViewSubtitle: document.getElementById("memory-view-subtitle"),
    memoryTotalPill: document.getElementById("memory-total-pill"),
    memoryContent: document.getElementById("memory-content"),
    viewItems: document.getElementById("view-items"),
    itemsViewTitle: document.getElementById("items-view-title"),
    itemsViewSubtitle: document.getElementById("items-view-subtitle"),
    itemsTotalPill: document.getElementById("items-total-pill"),
    itemsContent: document.getElementById("items-content"),
    viewOrch: document.getElementById("view-orch"),
    orchViewTitle: document.getElementById("orch-view-title"),
    orchViewSubtitle: document.getElementById("orch-view-subtitle"),
    orchLivePill: document.getElementById("orch-live-pill"),
    orchContent: document.getElementById("orch-content"),
    viewAutomations: document.getElementById("view-automations"),
    automationsViewTitle: document.getElementById("automations-view-title"),
    automationsViewSubtitle: document.getElementById("automations-view-subtitle"),
    automationsTotalPill: document.getElementById("automations-total-pill"),
    automationsContent: document.getElementById("automations-content"),
    sidebarBotSummary: document.getElementById("sidebar-bot-summary"),
    themeToggle: document.getElementById("theme-toggle"),
    themeToggleIcon: document.getElementById("theme-toggle-icon"),
    themeToggleLabel: document.getElementById("theme-toggle-label"),
    langToggle: document.getElementById("lang-toggle"),
    logoutBtn: document.getElementById("logout-btn"),
    logoutIcon: document.getElementById("logout-icon"),
    logoutLabel: document.getElementById("logout-label"),
    mobileMenuBtn: document.getElementById("mobile-menu-btn"),
    topbarTitle: document.getElementById("topbar-title"),
    topbarBotPill: document.getElementById("topbar-bot-pill"),
    needsYouBtn: document.getElementById("needs-you-btn"),
    needsYouLabel: document.getElementById("needs-you-label"),
    needsYouCount: document.getElementById("needs-you-count"),
    sseBadge: document.getElementById("sse-badge"),
    sseBadgeText: document.getElementById("sse-badge-text"),
    globalRefreshBtn: document.getElementById("global-refresh-btn"),
    globalRefreshIcon: document.getElementById("global-refresh-icon"),
    globalRefreshLabel: document.getElementById("global-refresh-label"),
    viewChat: document.getElementById("view-chat"),
    chatConfirmBanner: document.getElementById("chat-confirm-banner"),
    threadScroll: document.getElementById("thread-scroll"),
    threadHeaderMeta: document.getElementById("thread-header-meta"),
    threadList: document.getElementById("thread-list"),
    composerForm: document.getElementById("composer-form"),
    codingPlanCard: document.getElementById("coding-plan-card"),
    composerRoleSwitch: document.getElementById("composer-role-switch"),
    roleChatBtn: document.getElementById("role-chat-btn"),
    roleCodingBtn: document.getElementById("role-coding-btn"),
    codingWorkspaceBar: document.getElementById("coding-workspace-bar"),
    labelCodingWorkspace: document.getElementById("label-coding-workspace"),
    codingWorkspaceInput: document.getElementById("coding-workspace-input"),
    codingModeHint: document.getElementById("coding-mode-hint"),
    composerParentBar: document.getElementById("composer-parent-bar"),
    composerParentLabel: document.getElementById("composer-parent-label"),
    composerParentClear: document.getElementById("composer-parent-clear"),
    promptInput: document.getElementById("prompt-input"),
    labelModeSelect: document.getElementById("label-mode-select"),
    modeSelect: document.getElementById("mode-select"),
    customPinnedWrap: document.getElementById("custom-pinned-wrap"),
    customPinnedInput: document.getElementById("custom-pinned-input"),
    customPinnedApply: document.getElementById("custom-pinned-apply"),
    customPinnedCancel: document.getElementById("custom-pinned-cancel"),
    labelThinkingSelect: document.getElementById("label-thinking-select"),
    thinkingSelect: document.getElementById("thinking-select"),
    dryRunWrap: document.getElementById("dry-run-wrap"),
    dryRunCheckbox: document.getElementById("dry-run-checkbox"),
    dryRunLabel: document.getElementById("dry-run-label"),
    requireConfirmCheckbox: document.getElementById("require-confirm-checkbox"),
    requireConfirmLabel: document.getElementById("require-confirm-label"),
    composerHint: document.getElementById("composer-hint"),
    resetChatBtn: document.getElementById("reset-chat-btn"),
    sendBtn: document.getElementById("send-btn"),
    viewTasks: document.getElementById("view-tasks"),
    tasksViewTitle: document.getElementById("tasks-view-title"),
    tasksViewSubtitle: document.getElementById("tasks-view-subtitle"),
    taskSearchInput: document.getElementById("task-search-input"),
    taskTotalPill: document.getElementById("task-total-pill"),
    tasksKpiBar: document.getElementById("tasks-kpi-bar"),
    tasksConfirmSection: document.getElementById("tasks-confirm-section"),
    confirmSectionTitle: document.getElementById("confirm-section-title"),
    confirmSectionCount: document.getElementById("confirm-section-count"),
    tasksConfirmList: document.getElementById("tasks-confirm-list"),
    taskList: document.getElementById("task-list"),
    viewSkills: document.getElementById("view-skills"),
    skillsViewTitle: document.getElementById("skills-view-title"),
    skillsViewSubtitle: document.getElementById("skills-view-subtitle"),
    skillsBotPill: document.getElementById("skills-bot-pill"),
    skillsKpiBar: document.getElementById("skills-kpi-bar"),
    skillsContent: document.getElementById("skills-content"),
    viewOntology: document.getElementById("view-ontology"),
    ontologyViewTitle: document.getElementById("ontology-view-title"),
    ontologyViewSubtitle: document.getElementById("ontology-view-subtitle"),
    ontologyBotPill: document.getElementById("ontology-bot-pill"),
    ontologyDriftBanner: document.getElementById("ontology-drift-banner"),
    ontologyContent: document.getElementById("ontology-content"),
    viewJev: document.getElementById("view-jev"),
    jevViewTitle: document.getElementById("jev-view-title"),
    jevViewSubtitle: document.getElementById("jev-view-subtitle"),
    jevModeBadge: document.getElementById("jev-mode-badge"),
    agentsRouterSection: document.getElementById("agents-router-section"),
    jevContent: document.getElementById("jev-content"),
    viewCua: document.getElementById("view-cua"),
    cuaViewTitle: document.getElementById("cua-view-title"),
    cuaViewSubtitle: document.getElementById("cua-view-subtitle"),
    cuaStatusBadge: document.getElementById("cua-status-badge"),
    cuaContent: document.getElementById("cua-content"),
    inspectorBackdrop: document.getElementById("inspector-backdrop"),
    inspectorDrawer: document.getElementById("inspector-drawer"),
    inspectorTitle: document.getElementById("inspector-title"),
    inspectorHeaderId: document.getElementById("inspector-header-id"),
    inspectorCloseBtn: document.getElementById("inspector-close-btn"),
    detailEmpty: document.getElementById("detail-empty"),
    detailContent: document.getElementById("detail-content")
  };

  function t(key) {
    const dict = I18N[state.lang] || I18N.en;
    return dict[key] !== undefined ? dict[key] : (I18N.en[key] || key);
  }

  function safeStorageGet(key) {
    try {
      return window.localStorage ? window.localStorage.getItem(key) : null;
    } catch (_err) {
      return null;
    }
  }

  function safeStorageSet(key, val) {
    try {
      if (window.localStorage) {
        window.localStorage.setItem(key, val);
      }
    } catch (_err) {
      // ignore storage errors
    }
  }

  function el(tag, className, text) {
    const node = document.createElement(tag);
    if (className) {
      node.className = className;
    }
    if (text !== undefined && text !== null) {
      node.textContent = String(text);
    }
    return node;
  }

  function clearNode(node) {
    while (node.firstChild) {
      node.removeChild(node.firstChild);
    }
  }

  function svgEl(tag, attrs) {
    const node = document.createElementNS(SVG_NS, tag);
    const keys = Object.keys(attrs || {});
    for (let i = 0; i < keys.length; i += 1) {
      node.setAttribute(keys[i], String(attrs[keys[i]]));
    }
    return node;
  }

  function makeSvgIcon(name, sizeClass) {
    const svg = svgEl("svg", {
      viewBox: "0 0 24 24",
      fill: "none",
      stroke: "currentColor",
      "stroke-width": "1.9",
      "stroke-linecap": "round",
      "stroke-linejoin": "round",
      "aria-hidden": "true"
    });
    svg.setAttribute("class", sizeClass ? "svg-icon " + sizeClass : "svg-icon");
    if (name === "logo") {
      svg.appendChild(svgEl("rect", { x: "3", y: "3", width: "18", height: "18", rx: "5" }));
      svg.appendChild(svgEl("path", { d: "M9 9v6a2 2 0 0 1-2 2" }));
      svg.appendChild(svgEl("path", { d: "M13 9h2a2 2 0 0 1 0 4h-2V9Z" }));
      svg.appendChild(svgEl("path", { d: "M13 13h2.4a2 2 0 0 1 0 4H13v-4Z" }));
    } else if (name === "chat") {
      svg.appendChild(svgEl("path", { d: "M21 15a2 2 0 0 1-2 2H7l-4 4V5a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2z" }));
    } else if (name === "tasks") {
      svg.appendChild(svgEl("rect", { x: "3", y: "4", width: "18", height: "16", rx: "2" }));
      svg.appendChild(svgEl("path", { d: "M8 9h8M8 13h5M8 17h3" }));
    } else if (name === "skills") {
      svg.appendChild(svgEl("path", { d: "M12 2l2.4 7.4L22 12l-7.6 2.6L12 22l-2.4-7.4L2 12l7.6-2.6z" }));
    } else if (name === "ontology") {
      svg.appendChild(svgEl("circle", { cx: "6", cy: "6", r: "3" }));
      svg.appendChild(svgEl("circle", { cx: "18", cy: "6", r: "3" }));
      svg.appendChild(svgEl("circle", { cx: "12", cy: "18", r: "3" }));
      svg.appendChild(svgEl("path", { d: "M8.8 7.4L10.8 15.2M15.2 7.4L13.2 15.2M9 6h6" }));
    } else if (name === "jev") {
      svg.appendChild(svgEl("path", { d: "M13 2L3 14h8l-1 8 10-12h-8z" }));
    } else if (name === "cua") {
      svg.appendChild(svgEl("path", { d: "M12 2l8 4v6c0 5-3.4 9.7-8 10-4.6-.3-8-5-8-10V6l8-4z" }));
      svg.appendChild(svgEl("path", { d: "M9 12l2 2 4-4" }));
    } else if (name === "sun") {
      svg.appendChild(svgEl("circle", { cx: "12", cy: "12", r: "4" }));
      svg.appendChild(svgEl("path", { d: "M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M6.3 17.7l-1.4 1.4M19.1 4.9l-1.4 1.4" }));
    } else if (name === "moon") {
      svg.appendChild(svgEl("path", { d: "M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z" }));
    } else if (name === "logout") {
      svg.appendChild(svgEl("path", { d: "M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" }));
      svg.appendChild(svgEl("path", { d: "M16 17l5-5-5-5M21 12H9" }));
    } else if (name === "menu") {
      svg.appendChild(svgEl("path", { d: "M4 6h16M4 12h16M4 18h16" }));
    } else if (name === "close") {
      svg.appendChild(svgEl("path", { d: "M18 6L6 18M6 6l12 12" }));
    } else if (name === "refresh") {
      svg.appendChild(svgEl("path", { d: "M21 12a9 9 0 1 1-2.64-6.36" }));
      svg.appendChild(svgEl("path", { d: "M21 3v6h-6" }));
    } else if (name === "shield") {
      svg.appendChild(svgEl("path", { d: "M12 2l8 4v6c0 5-3.4 9.7-8 10-4.6-.3-8-5-8-10V6l8-4z" }));
    }
    return svg;
  }

  function mountStaticIcons() {
    clearNode(dom.authLogoSlot);
    dom.authLogoSlot.appendChild(makeSvgIcon("logo", "is-logo"));
    clearNode(dom.brandLogoSlot);
    dom.brandLogoSlot.appendChild(makeSvgIcon("logo", "is-logo"));
    clearNode(dom.sidebarCloseBtn);
    dom.sidebarCloseBtn.appendChild(makeSvgIcon("close", ""));
    clearNode(dom.mobileMenuBtn);
    dom.mobileMenuBtn.appendChild(makeSvgIcon("menu", ""));
    clearNode(dom.inspectorCloseBtn);
    dom.inspectorCloseBtn.appendChild(makeSvgIcon("close", ""));
    clearNode(dom.globalRefreshIcon);
    dom.globalRefreshIcon.appendChild(makeSvgIcon("refresh", "is-sm"));
    clearNode(dom.logoutIcon);
    dom.logoutIcon.appendChild(makeSvgIcon("logout", "is-sm"));

    const iconSlots = document.querySelectorAll(".nav-item-icon[data-icon]");
    for (let i = 0; i < iconSlots.length; i += 1) {
      const slot = iconSlots[i];
      clearNode(slot);
      slot.appendChild(makeSvgIcon(slot.getAttribute("data-icon"), ""));
    }
    updateThemeIcon();
  }

  function updateThemeIcon() {
    clearNode(dom.themeToggleIcon);
    dom.themeToggleIcon.appendChild(makeSvgIcon(state.theme === "dark" ? "sun" : "moon", "is-sm"));
  }

  function safeStr(val) {
    if (val === null || val === undefined) {
      return "";
    }
    return typeof val === "string" ? val : String(val);
  }

  function truncate(str, maxLen) {
    const text = safeStr(str).replace(/\s+/g, " ").trim();
    if (text.length <= maxLen) {
      return text;
    }
    return text.slice(0, Math.max(0, maxLen - 1)) + "…";
  }

  function shortHash(raw) {
    const s = safeStr(raw).trim();
    if (s.length <= 16) {
      return s;
    }
    return s.slice(0, 8) + "…" + s.slice(-6);
  }

  function makeHashPill(rawHash, labelPrefix) {
    const full = safeStr(rawHash).trim();
    const wrap = el("div", "hash-row");
    if (labelPrefix) {
      wrap.appendChild(el("span", "hash-label", labelPrefix));
    }
    const expanded = state.expandedHashes.has(full);
    const btn = el("button", "hash-pill" + (expanded ? " is-expanded" : ""), expanded ? full : shortHash(full));
    btn.type = "button";
    btn.setAttribute("title", full + " — " + t("evolveHashExpand"));
    btn.addEventListener("click", function () {
      if (state.expandedHashes.has(full)) {
        state.expandedHashes.delete(full);
      } else {
        state.expandedHashes.add(full);
      }
      renderEvolveViews();
    });
    wrap.appendChild(btn);
    return wrap;
  }

  function makeMeter(value, maxVal, toneClass, ariaLabel) {
    const bar = document.createElement("progress");
    bar.className = "meter" + (toneClass ? " " + toneClass : "");
    bar.setAttribute("max", String(maxVal || 100));
    const clamped = Math.max(0, Math.min(maxVal || 100, Number(value || 0)));
    bar.setAttribute("value", String(clamped));
    if (ariaLabel) {
      bar.setAttribute("aria-label", ariaLabel);
    }
    bar.value = clamped;
    return bar;
  }

  function formatBytes(bytes) {
    const n = Number(bytes || 0);
    if (n >= 1024 * 1024) return (n / (1024 * 1024)).toFixed(2) + " MiB";
    if (n >= 1024) return (n / 1024).toFixed(1) + " KiB";
    return n + " B";
  }

  function formatLatency(ms) {
    if (typeof ms !== "number" || !Number.isFinite(ms) || ms < 0) {
      return "";
    }
    if (ms >= 1000) {
      return (ms / 1000).toFixed(ms >= 10000 ? 1 : 2) + "s";
    }
    return Math.round(ms) + "ms";
  }

  function formatTimestamp(raw, compact) {
    if (raw === null || raw === undefined || raw === "") {
      return "—";
    }
    let date = null;
    if (typeof raw === "number" && Number.isFinite(raw)) {
      date = new Date(raw < 1e12 ? raw * 1000 : raw);
    } else if (typeof raw === "string") {
      const trimmed = raw.trim();
      if (/^\d+$/.test(trimmed)) {
        const num = Number(trimmed);
        date = new Date(num < 1e12 ? num * 1000 : num);
      } else {
        date = new Date(trimmed);
      }
    }
    if (!date || Number.isNaN(date.getTime())) {
      return safeStr(raw);
    }
    const pad = function (n) { return n < 10 ? "0" + n : String(n); };
    const time = pad(date.getHours()) + ":" + pad(date.getMinutes()) + ":" + pad(date.getSeconds());
    if (compact) {
      return time;
    }
    return date.getFullYear() + "-" + pad(date.getMonth() + 1) + "-" + pad(date.getDate()) + " " + time;
  }

  function botMonogram(bot) {
    const src = safeStr(bot.name || bot.slug).trim();
    if (!src) return "JB";
    const parts = src.split(/[\s_-]+/).filter(Boolean);
    if (parts.length >= 2) {
      return (parts[0].charAt(0) + parts[1].charAt(0)).toUpperCase();
    }
    return src.slice(0, 2).toUpperCase();
  }

  function isTerminalState(taskState) {
    return taskState === "done" || taskState === "failed" || taskState === "cancelled";
  }

  function statusLabel(taskState) {
    if (taskState === "queued") return t("statusQueued");
    if (taskState === "running") return t("statusRunning");
    if (taskState === "needs_confirm") return t("statusNeedsConfirm");
    if (taskState === "done") return t("statusDone");
    if (taskState === "failed") return t("statusFailed");
    if (taskState === "cancelled") return t("statusCancelled");
    return safeStr(taskState);
  }

  function makeStatusPill(taskState) {
    const safeState = ["queued", "running", "needs_confirm", "done", "failed", "cancelled"].indexOf(taskState) >= 0
      ? taskState
      : "queued";
    const pill = el("span", "status-pill status-" + safeState);
    if (safeState === "running") {
      const spin = el("span", "spinner");
      spin.setAttribute("aria-hidden", "true");
      pill.appendChild(spin);
    }
    pill.appendChild(document.createTextNode(statusLabel(safeState)));
    return pill;
  }

  function showToast(message, kind) {
    const toast = el("div", "toast" + (kind ? " is-" + kind : ""), message);
    toast.setAttribute("role", kind === "error" ? "alert" : "status");
    dom.toastContainer.appendChild(toast);
    window.setTimeout(function () {
      if (toast.parentNode) {
        toast.parentNode.removeChild(toast);
      }
    }, TOAST_TTL_MS);
  }

  function getSelectedBotObj() {
    if (!state.selectedBot) {
      return null;
    }
    for (let i = 0; i < state.bots.length; i += 1) {
      if (state.bots[i].slug === state.selectedBot) {
        return state.bots[i];
      }
    }
    return null;
  }

  function routeBadgeText(task) {
    if (task.provider && task.model) {
      return task.provider + "/" + task.model;
    }
    if (task.model) return task.model;
    if (task.provider) return task.provider;
    if (task.route_summary) return truncate(task.route_summary, 28);
    return "";
  }

  function thinkingBadgeText(task) {
    const req = safeStr(task.requested_thinking);
    const eff = safeStr(task.effective_thinking);
    if (eff && req && eff !== req && req !== "auto") {
      return req + "→" + eff;
    }
    return eff || req;
  }

  function applyTheme(theme, persist) {
    state.theme = theme === "light" ? "light" : "dark";
    document.documentElement.setAttribute("data-theme", state.theme);
    if (persist) {
      state.themeExplicit = true;
      safeStorageSet(STORAGE_THEME_KEY, state.theme);
    }
    dom.themeToggleLabel.textContent = state.theme === "dark" ? t("themeToLight") : t("themeToDark");
    updateThemeIcon();
    document.querySelectorAll(".w4-visual-frame").forEach(function (frame) {
      if (frame.dataset && frame.dataset.rawSrcdoc) {
        frame.setAttribute("srcdoc", buildThemedVisualSrcdoc(frame.dataset.rawSrcdoc));
      }
    });
  }

  function initTheme() {
    const saved = safeStorageGet(STORAGE_THEME_KEY);
    if (saved === "light" || saved === "dark") {
      state.themeExplicit = true;
      applyTheme(saved, false);
    } else {
      const prefersLight = window.matchMedia && window.matchMedia("(prefers-color-scheme: light)").matches;
      applyTheme(prefersLight ? "light" : "dark", false);
    }
    if (window.matchMedia) {
      const mq = window.matchMedia("(prefers-color-scheme: light)");
      const handler = function (e) {
        if (!state.themeExplicit) {
          applyTheme(e.matches ? "light" : "dark", false);
        }
      };
      if (typeof mq.addEventListener === "function") {
        mq.addEventListener("change", handler);
      }
    }
  }

  function initLang() {
    const saved = safeStorageGet(STORAGE_LANG_KEY);
    if (saved === "ko" || saved === "en") {
      state.lang = saved;
    }
    applyStaticI18n();
  }

  function viewTitleKey(view) {
    if (view === "tasks") return "navTasks";
    if (view === "skills") return "navSkills";
    if (view === "ontology") return "navOntology";
    if (view === "jev") return "navJev";
    if (view === "cua") return "navCua";
    if (view === "items") return "navItems";
    if (view === "orch") return "navOrch";
    if (view === "automations") return "navAutomations";
    if (view === "sessions") return "navSessions";
    if (view === "plugins") return "navPlugins";
    if (view === "tools") return "navTools";
    if (view === "connectors") return "navConnectors";
    if (view === "webhooks") return "navWebhooks";
    if (view === "suggestions") return "navSuggestions";
    if (view === "memory") return "navMemory";
    return "navChat";
  }

  function applyStaticI18n() {
    document.documentElement.lang = state.lang;
    document.title = t("title");
    dom.authTitle.textContent = t("authTitle");
    dom.authSubtitle.textContent = t("authSubtitle");
    dom.authTokenLabel.textContent = t("authTokenLabel");
    dom.authTokenInput.setAttribute("placeholder", t("authTokenPlaceholder"));
    dom.authSubmitBtn.textContent = t("authSubmit");
    dom.labelBotsGroup.textContent = t("groupBots");
    dom.navGroupWorkspaceLabel.textContent = t("groupWorkspace");
    dom.navGroupEvolveLabel.textContent = t("groupEvolve");
    dom.navChatLabel.textContent = t("navChat");
    dom.navTasksLabel.textContent = t("navTasks");
    dom.navSkillsLabel.textContent = t("navSkills");
    dom.navOntologyLabel.textContent = t("navOntology");
    dom.navJevLabel.textContent = t("navJev");
    dom.navCuaLabel.textContent = t("navCua");
    if (dom.navGroupOrchLabel) dom.navGroupOrchLabel.textContent = t("groupOrch");
    if (dom.navItemsLabel) dom.navItemsLabel.textContent = t("navItems");
    if (dom.navOrchLabel) dom.navOrchLabel.textContent = t("navOrch");
    if (dom.navAutomationsLabel) dom.navAutomationsLabel.textContent = t("navAutomations");
    if (dom.itemsViewTitle) dom.itemsViewTitle.textContent = t("navItems");
    if (dom.itemsViewSubtitle) dom.itemsViewSubtitle.textContent = t("viewItemsSubtitle");
    if (dom.orchViewTitle) dom.orchViewTitle.textContent = t("navOrch");
    if (dom.orchViewSubtitle) dom.orchViewSubtitle.textContent = t("viewOrchSubtitle");
    if (dom.automationsViewTitle) dom.automationsViewTitle.textContent = t("navAutomations");
    if (dom.automationsViewSubtitle) dom.automationsViewSubtitle.textContent = t("viewAutomationsSubtitle");
    if (dom.navGroupW3Label) dom.navGroupW3Label.textContent = t("groupW3");
    if (dom.navSessionsLabel) dom.navSessionsLabel.textContent = t("navSessions");
    if (dom.navPluginsLabel) dom.navPluginsLabel.textContent = t("navPlugins");
    if (dom.navToolsLabel) dom.navToolsLabel.textContent = t("navTools");
    if (dom.sessionsViewTitle) dom.sessionsViewTitle.textContent = t("navSessions");
    if (dom.sessionsViewSubtitle) dom.sessionsViewSubtitle.textContent = t("viewSessionsSubtitle");
    if (dom.pluginsViewTitle) dom.pluginsViewTitle.textContent = t("navPlugins");
    if (dom.pluginsViewSubtitle) dom.pluginsViewSubtitle.textContent = t("viewPluginsSubtitle");
    if (dom.toolsViewTitle) dom.toolsViewTitle.textContent = t("navTools");
    if (dom.toolsViewSubtitle) dom.toolsViewSubtitle.textContent = t("viewToolsSubtitle");
    if (dom.navGroupW4Label) dom.navGroupW4Label.textContent = t("groupW4");
    if (dom.navConnectorsLabel) dom.navConnectorsLabel.textContent = t("navConnectors");
    if (dom.navWebhooksLabel) dom.navWebhooksLabel.textContent = t("navWebhooks");
    if (dom.navSuggestionsLabel) dom.navSuggestionsLabel.textContent = t("navSuggestions");
    if (dom.navMemoryLabel) dom.navMemoryLabel.textContent = t("navMemory");
    if (dom.connectorsViewTitle) dom.connectorsViewTitle.textContent = t("navConnectors");
    if (dom.connectorsViewSubtitle) dom.connectorsViewSubtitle.textContent = t("viewConnectorsSubtitle");
    if (dom.webhooksViewTitle) dom.webhooksViewTitle.textContent = t("navWebhooks");
    if (dom.webhooksViewSubtitle) dom.webhooksViewSubtitle.textContent = t("viewWebhooksSubtitle");
    if (dom.suggestionsViewTitle) dom.suggestionsViewTitle.textContent = t("navSuggestions");
    if (dom.suggestionsViewSubtitle) dom.suggestionsViewSubtitle.textContent = t("viewSuggestionsSubtitle");
    if (dom.memoryViewTitle) dom.memoryViewTitle.textContent = t("navMemory");
    if (dom.memoryViewSubtitle) dom.memoryViewSubtitle.textContent = t("viewMemorySubtitle");
    dom.mobileMenuBtn.setAttribute("aria-label", t("openNav"));
    dom.sidebarCloseBtn.setAttribute("aria-label", t("closeNav"));
    dom.inspectorCloseBtn.setAttribute("aria-label", t("closeInspector"));
    dom.inspectorTitle.textContent = t("inspectorTitle");
    dom.detailEmpty.textContent = t("detailEmpty");
    dom.needsYouLabel.textContent = t("needsYou");
    dom.globalRefreshLabel.textContent = t("refresh");
    dom.globalRefreshBtn.setAttribute("aria-label", t("refresh"));
    dom.langToggle.textContent = t("langToggle");
    dom.themeToggleLabel.textContent = state.theme === "dark" ? t("themeToLight") : t("themeToDark");
    dom.logoutLabel.textContent = t("signOut");
    dom.logoutBtn.setAttribute("aria-label", t("signOut"));
    dom.labelModeSelect.textContent = t("labelMode");
    dom.labelThinkingSelect.textContent = t("labelThinking");
    dom.customPinnedInput.setAttribute("placeholder", t("customPinnedPlaceholder"));
    dom.customPinnedApply.textContent = t("apply");
    dom.customPinnedCancel.textContent = t("cancel");
    dom.composerRoleSwitch.setAttribute("aria-label", t("roleSwitchAria"));
    dom.roleChatBtn.textContent = t("roleChat");
    dom.roleCodingBtn.textContent = t("roleCoding");
    dom.labelCodingWorkspace.textContent = t("codingWorkspaceLabel");
    dom.codingWorkspaceInput.setAttribute("placeholder", t("codingWorkspacePlaceholder"));
    dom.codingModeHint.textContent = t("codingModeHint");
    syncComposerRoleUi();
    dom.requireConfirmLabel.textContent = t("requireConfirmLabel");
    dom.composerHint.textContent = t("composerHint");
    dom.resetChatBtn.textContent = t("resetChat");
    dom.composerParentClear.setAttribute("aria-label", t("parentClearAria"));
    dom.tasksViewTitle.textContent = t("navTasks");
    dom.tasksViewSubtitle.textContent = t("viewTasksSubtitle");
    dom.taskSearchInput.setAttribute("placeholder", t("searchPlaceholder"));
    dom.confirmSectionTitle.textContent = t("needsConfirmTitle");
    dom.skillsViewTitle.textContent = t("navSkills");
    dom.skillsViewSubtitle.textContent = t("viewSkillsSubtitle");
    dom.ontologyViewTitle.textContent = t("navOntology");
    dom.ontologyViewSubtitle.textContent = t("viewOntologySubtitle");
    dom.jevViewTitle.textContent = t("navJev");
    dom.jevViewSubtitle.textContent = t("viewJevSubtitle");
    dom.cuaViewTitle.textContent = t("navCua");
    dom.cuaViewSubtitle.textContent = t("viewCuaSubtitle");
    dom.topbarTitle.textContent = t(viewTitleKey(state.activeView));
    updateSseBadge(state.sseStatus);
    updateExecutorUi();
    // Refresh ALL select signatures so inherited thinking label translates cleanly
    state.modeSelectSig = "";
    state.thinkingSelectSig = "";
    syncSelectors();
  }

  function updateSseBadge(status) {
    state.sseStatus = status;
    dom.sseBadge.className = "sse-badge";
    if (status === "live") {
      dom.sseBadge.classList.add("is-live");
      dom.sseBadgeText.textContent = t("sseLive");
    } else if (status === "connecting") {
      dom.sseBadge.classList.add("is-connecting");
      dom.sseBadgeText.textContent = t("sseConnecting");
    } else if (status === "reconnecting") {
      dom.sseBadge.classList.add("is-reconnecting");
      dom.sseBadgeText.textContent = t("sseReconnecting");
    } else if (status === "auth") {
      dom.sseBadge.classList.add("is-auth");
      dom.sseBadgeText.textContent = t("sseAuth");
    } else {
      dom.sseBadge.classList.add("is-disconnected");
      dom.sseBadgeText.textContent = t("sseDisconnected");
    }
  }

  function updateExecutorUi() {
    const ex = state.executor || { enabled: false, dry_run: false, in_flight: 0 };
    dom.executorBadge.className = "badge";
    if (!ex.enabled) {
      dom.executorBadge.classList.add("badge-neutral");
      dom.executorBadge.textContent = t("execObserver");
    } else if (ex.dry_run) {
      dom.executorBadge.classList.add("badge-dry");
      dom.executorBadge.textContent = t("execDryRun");
    } else {
      dom.executorBadge.classList.add("badge-live");
      dom.executorBadge.textContent = t("execLive");
    }
    const flight = typeof ex.in_flight === "number" ? ex.in_flight : 0;
    dom.executorBadge.setAttribute("title", flight > 0 ? flight + " " + t("execInFlight") : "");

    if (ex.dry_run) {
      dom.dryRunCheckbox.checked = true;
      dom.dryRunCheckbox.disabled = true;
      dom.dryRunWrap.classList.add("is-forced");
      dom.dryRunLabel.textContent = t("dryRunForced");
    } else {
      dom.dryRunCheckbox.disabled = false;
      dom.dryRunWrap.classList.remove("is-forced");
      dom.dryRunLabel.textContent = t("dryRunLabel");
    }
  }

  async function apiFetch(path, options) {
    const opts = options || {};
    const method = (opts.method || "GET").toUpperCase();
    const headers = { Accept: "application/json" };
    if (method !== "GET" && method !== "HEAD" && path !== "/api/ui/auth" && state.csrfToken) {
      headers["X-Jeo-Csrf-Token"] = state.csrfToken;
    }
    let body = undefined;
    if (opts.body !== undefined) {
      headers["Content-Type"] = "application/json";
      body = JSON.stringify(opts.body);
    }
    let res = null;
    try {
      res = await fetch(path, {
        method: method,
        credentials: "same-origin",
        headers: headers,
        body: body
      });
    } catch (_err) {
      return { ok: false, status: 0, data: { error: t("networkError") } };
    }
    let data = null;
    try {
      const text = await res.text();
      data = text ? JSON.parse(text) : {};
    } catch (_err) {
      data = {};
    }
    return { ok: res.ok, status: res.status, data: data };
  }

  function extractErrMsg(data, status) {
    if (data && typeof data === "object") {
      if (typeof data.error === "string" && data.error) return data.error;
      if (typeof data.message === "string" && data.message) return data.message;
    }
    return t("toastLoadFailed") + " (" + status + ")";
  }

  function closeSse() {
    if (state.sseRetryTimer !== null) {
      window.clearTimeout(state.sseRetryTimer);
      state.sseRetryTimer = null;
    }
    if (state.sseSource) {
      state.sseSource.close();
      state.sseSource = null;
    }
  }

  function clearSessionData() {
    state.csrfToken = "";
    state.bots = [];
    state.activeBot = null;
    state.selectedBot = "";
    state.router = null;
    state.agents = null;
    state.agentsBusy = false;
    state.apiProviders = [];
    state.providersBusy = false;
    state.providersVaultError = null;
    state.providerDrafts = Object.create(null);
    state.composerRole = "chat";
    state.lastCodingPlan = null;
    state.evolve = null;
    state.evolveFetchSeq += 1;
    state.evolveOwnerChecks.clear();
    state.evolveBusy.clear();
    state.expandedHashes.clear();
    state.pendingRollbackConfirmKey = null;
    state.latestEventId = 0;
    state.tasksById.clear();
    state.taskEventsById.clear();
    state.selectedTaskId = null;
    state.inspectorOpen = false;
    state.replyParentId = null;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    state.pendingConfirm.clear();
    state.pendingCancel.clear();
    state.notifiedConfirmIds.clear();
    state.counts = { queued: 0, running: 0, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 };
    state.modeSelectSig = "";
    state.thinkingSelectSig = "";
    if (dom.promptInput) {
      dom.promptInput.value = "";
    }
    closeInspector();
    closeDrawer();
    renderAll(false);
  }

  function showAuthOverlay(errorText) {
    state.authenticated = false;
    state.csrfToken = "";
    closeSse();
    updateSseBadge("auth");
    if (errorText) {
      dom.authError.textContent = errorText;
      dom.authError.hidden = false;
    } else {
      dom.authError.textContent = "";
      dom.authError.hidden = true;
    }
    dom.authOverlay.hidden = false;
    syncModalInert();
    window.setTimeout(function () {
      dom.authTokenInput.focus();
    }, 20);
  }

  function hideAuthOverlay() {
    state.authenticated = true;
    dom.authError.hidden = true;
    dom.authError.textContent = "";
    dom.authOverlay.hidden = true;
    syncModalInert();
  }

  function recomputeCountsFallback() {
    const c = { queued: 0, running: 0, needs_confirm: 0, done: 0, failed: 0, cancelled: 0 };
    state.tasksById.forEach(function (task) {
      if (task && c[task.state] !== undefined) {
        c[task.state] += 1;
      }
    });
    return c;
  }

  function applyCounts(counts) {
    if (counts && typeof counts === "object") {
      state.counts = {
        queued: Number(counts.queued || 0),
        running: Number(counts.running || 0),
        needs_confirm: Number(counts.needs_confirm || 0),
        done: Number(counts.done || 0),
        failed: Number(counts.failed || 0),
        cancelled: Number(counts.cancelled || 0)
      };
    } else {
      state.counts = recomputeCountsFallback();
    }
  }

  function upsertTask(task) {
    if (!task || typeof task.id !== "number") {
      return;
    }
    state.tasksById.set(task.id, task);
  }

  function appendTaskEvent(taskId, evt) {
    if (typeof taskId !== "number" || !evt || typeof evt !== "object") {
      return;
    }
    let list = state.taskEventsById.get(taskId);
    if (!list) {
      list = [];
      state.taskEventsById.set(taskId, list);
    }
    const exists = list.some(function (item) {
      return item && evt.id !== undefined && item.id === evt.id;
    });
    if (!exists) {
      list.push(evt);
      list.sort(function (a, b) {
        return Number(a.id || 0) - Number(b.id || 0);
      });
    }
    if (typeof evt.id === "number" && evt.id > state.latestEventId) {
      state.latestEventId = evt.id;
    }
  }

  function applySnapshot(payload, replaceTasks) {
    if (!payload || typeof payload !== "object") {
      return;
    }
    if (Array.isArray(payload.bots)) {
      state.bots = payload.bots.slice();
    }
    if (typeof payload.active_bot === "string") {
      state.activeBot = payload.active_bot;
    }
    if (payload.router && typeof payload.router === "object") {
      state.router = payload.router;
    }
    if (payload.executor && typeof payload.executor === "object") {
      state.executor = payload.executor;
    }
    if (Array.isArray(payload.thinking_levels) && payload.thinking_levels.length > 0) {
      state.thinkingLevels = payload.thinking_levels.slice();
    }
    if (Array.isArray(payload.profiles) && payload.profiles.length > 0) {
      state.profiles = payload.profiles.slice();
    }
    if (typeof payload.schema_version === "number") {
      state.schemaVersion = payload.schema_version;
    }
    if (typeof payload.csrf_token === "string" && payload.csrf_token) {
      state.csrfToken = payload.csrf_token;
    }
    if (payload.evolve && typeof payload.evolve === "object") {
      if (!state.selectedBot || !payload.evolve.bot || payload.evolve.bot === state.selectedBot) {
        state.evolve = payload.evolve;
      }
    }
    if (typeof payload.latest_event_id === "number" && payload.latest_event_id > state.latestEventId) {
      state.latestEventId = payload.latest_event_id;
    }
    if (Array.isArray(payload.tasks)) {
      if (replaceTasks) {
        state.tasksById.clear();
      }
      for (let i = 0; i < payload.tasks.length; i += 1) {
        upsertTask(payload.tasks[i]);
      }
    }
    if (payload.counts) {
      applyCounts(payload.counts);
    } else if (Array.isArray(payload.tasks)) {
      applyCounts(null);
    }
    if (payload.items_counts && typeof payload.items_counts === "object") {
      state.itemCounts = payload.items_counts;
    }

    const validSelected = state.bots.some(function (b) { return b.slug === state.selectedBot; });
    if (!validSelected) {
      if (state.activeBot && state.bots.some(function (b) { return b.slug === state.activeBot; })) {
        state.selectedBot = state.activeBot;
      } else if (state.bots.length > 0) {
        state.selectedBot = state.bots[0].slug;
      } else {
        state.selectedBot = "";
      }
    }
    updateExecutorUi();
    syncSelectors();
    renderAll(false);
  }

  function syncSelectors() {
    const bot = getSelectedBotObj();
    const currentMode = bot ? safeStr(bot.execution_mode) : "";

    const profiles = state.profiles.length > 0 ? state.profiles : DEFAULT_PROFILES;
    const loggedInAgents = (state.agents && Array.isArray(state.agents.agents))
      ? state.agents.agents.filter(function (a) { return a && a.logged_in === true; })
      : [];
    const availApiProviders = Array.isArray(state.apiProviders)
      ? state.apiProviders.filter(function (p) { return p && p.available === true && p.provider; })
      : [];
    const routes = (state.router && Array.isArray(state.router.routes))
      ? state.router.routes.filter(function (r) { return r && r.enabled !== false && r.provider && r.model; })
      : [];
    const agentsModePart = loggedInAgents.map(function (a) {
      const ms = Array.isArray(a.models) ? a.models.filter(function (m) { return m && m.available; }) : [];
      return a.agent + ":" + (a.supports_chat === false ? "nc:" : "c:") + ms.map(function (m) { return m.id + "[" + safeStr(m.source) + "]"; }).join("+");
    }).join(";");
    const apiModePart = availApiProviders.map(function (p) {
      const ms = Array.isArray(p.models) ? p.models : [];
      return p.provider + ":" + safeStr(p.kind) + ":" + safeStr(p.auth_source) + ":" + ms.join("+");
    }).join(";");
    const modeSig = state.lang + "|" + state.composerRole + "|" + profiles.join(",") + "|" + agentsModePart + "|" + apiModePart + "|" +
      routes.map(function (r) { return r.provider + "/" + r.model + ":" + safeStr(r.cost_tier); }).join(",") +
      "|" + currentMode;

    if (modeSig !== state.modeSelectSig) {
      state.modeSelectSig = modeSig;
      clearNode(dom.modeSelect);
      const seen = new Set();

      const grpProfiles = el("optgroup");
      grpProfiles.setAttribute("label", t("groupProfiles"));
      for (let i = 0; i < profiles.length; i += 1) {
        const val = "router:" + profiles[i];
        if (!seen.has(val)) {
          seen.add(val);
          const opt = el("option", "", val);
          opt.value = val;
          grpProfiles.appendChild(opt);
        }
      }
      dom.modeSelect.appendChild(grpProfiles);

      if (loggedInAgents.length > 0) {
        const grpAgents = el("optgroup");
        grpAgents.setAttribute("label", t("groupAgents"));
        let agentOpts = 0;
        for (let i = 0; i < loggedInAgents.length; i += 1) {
          const ag = loggedInAgents[i];
          if (state.composerRole !== "coding" && ag.supports_chat === false) continue;
          const models = Array.isArray(ag.models) ? ag.models : [];
          for (let j = 0; j < models.length; j += 1) {
            const m = models[j];
            if (!m || !m.available || !m.id) continue;
            const val = "agent:" + ag.agent + "/" + m.id;
            if (!seen.has(val)) {
              seen.add(val);
              const srcTag = m.source === "discovered" ? t("agentsDiscoveredTag") : t("agentsCatalogTag");
              const opt = el("option", "", ag.agent + " / " + m.id + " [" + srcTag + "]");
              opt.value = val;
              grpAgents.appendChild(opt);
              agentOpts += 1;
            }
          }
        }
        if (agentOpts > 0) {
          dom.modeSelect.appendChild(grpAgents);
        }
      }

      if (availApiProviders.length > 0) {
        const grpApi = el("optgroup");
        grpApi.setAttribute("label", t("groupApiModels"));
        let apiOpts = 0;
        for (let i = 0; i < availApiProviders.length; i += 1) {
          const ap = availApiProviders[i];
          const models = Array.isArray(ap.models) && ap.models.length > 0 ? ap.models : [ap.default_model];
          const tag = ap.kind === "local" ? t("providersLocalBadge") : t("providersApiBadge");
          for (let j = 0; j < models.length; j += 1) {
            const mId = safeStr(models[j]);
            if (!mId) continue;
            const val = "pinned:" + ap.provider + "/" + mId;
            if (!seen.has(val)) {
              seen.add(val);
              const opt = el("option", "", ap.provider + " / " + mId + " [" + tag + "]");
              opt.value = val;
              grpApi.appendChild(opt);
              apiOpts += 1;
            }
          }
        }
        if (apiOpts > 0) {
          dom.modeSelect.appendChild(grpApi);
        }
      }

      if (routes.length > 0) {
        const grpRoutes = el("optgroup");
        grpRoutes.setAttribute("label", t("groupRoutes"));
        let routeOpts = 0;
        for (let i = 0; i < routes.length; i += 1) {
          const r = routes[i];
          if (state.composerRole !== "coding" && r.provider === "opencode-cli") continue;
          const val = "pinned:" + r.provider + "/" + r.model;
          if (!seen.has(val)) {
            seen.add(val);
            const suffix = r.cost_tier ? " (" + r.cost_tier + ")" : "";
            const opt = el("option", "", val + suffix);
            opt.value = val;
            grpRoutes.appendChild(opt);
            routeOpts += 1;
          }
        }
        if (routeOpts > 0) {
          dom.modeSelect.appendChild(grpRoutes);
        }
      }

      const grpPresets = el("optgroup");
      grpPresets.setAttribute("label", t("groupPresets"));
      let presetAdded = 0;
      for (let i = 0; i < COMMON_PINNED_PRESETS.length; i += 1) {
        const val = "pinned:" + COMMON_PINNED_PRESETS[i];
        if (!seen.has(val)) {
          seen.add(val);
          const opt = el("option", "", val);
          opt.value = val;
          grpPresets.appendChild(opt);
          presetAdded += 1;
        }
      }
      if (presetAdded > 0) {
        dom.modeSelect.appendChild(grpPresets);
      }

      if (currentMode && !seen.has(currentMode)) {
        const grpCurrent = el("optgroup");
        grpCurrent.setAttribute("label", t("groupCurrent"));
        const opt = el("option", "", currentMode);
        opt.value = currentMode;
        grpCurrent.appendChild(opt);
        dom.modeSelect.appendChild(grpCurrent);
      }

      const customOpt = el("option", "", t("customPinnedOption"));
      customOpt.value = CUSTOM_PINNED_VALUE;
      dom.modeSelect.appendChild(customOpt);
    }

    if (!state.customPinnedOpen && currentMode) {
      dom.modeSelect.value = currentMode;
    }

    const levels = state.thinkingLevels.length > 0 ? state.thinkingLevels : DEFAULT_THINKING;
    const inheritedLevel = (bot && !bot.thinking && bot.effective_thinking)
      ? bot.effective_thinking
      : ((state.router && state.router.default_thinking) ? state.router.default_thinking : "auto");
    const thinkSig = state.lang + "|" + inheritedLevel + "|" + levels.join(",");
    if (thinkSig !== state.thinkingSelectSig) {
      state.thinkingSelectSig = thinkSig;
      clearNode(dom.thinkingSelect);
      const inheritOpt = el("option", "", t("thinkingInheritPrefix") + inheritedLevel + ")");
      inheritOpt.value = "";
      dom.thinkingSelect.appendChild(inheritOpt);
      for (let i = 0; i < levels.length; i += 1) {
        const opt = el("option", "", levels[i]);
        opt.value = levels[i];
        dom.thinkingSelect.appendChild(opt);
      }
    }
    const botThinking = bot && bot.thinking ? bot.thinking : "";
    dom.thinkingSelect.value = botThinking;
    dom.modeSelect.disabled = !bot;
    dom.thinkingSelect.disabled = !bot;
    dom.resetChatBtn.disabled = !bot;
  }

  let lastDrawerTrigger = null;
  let lastInspectorTrigger = null;
  let lastInspectorTriggerMeta = null;

  function syncModalInert() {
    const authOpen = !dom.authOverlay.hidden;
    const isMobile = window.innerWidth < 1024;
    if (dom.appShell) {
      dom.appShell.inert = authOpen;
    }
    if (authOpen) {
      return;
    }
    if (state.inspectorOpen) {
      dom.navSidebar.inert = true;
      if (dom.mainColumn) {
        dom.mainColumn.inert = true;
      }
      dom.inspectorDrawer.inert = false;
    } else if (isMobile && state.drawerOpen) {
      dom.navSidebar.inert = false;
      if (dom.mainColumn) {
        dom.mainColumn.inert = true;
      }
      dom.inspectorDrawer.inert = true;
    } else {
      dom.navSidebar.inert = isMobile;
      if (dom.mainColumn) {
        dom.mainColumn.inert = false;
      }
      dom.inspectorDrawer.inert = true;
    }
  }

  function getFocusableElements(container) {
    if (!container) {
      return [];
    }
    const nodes = container.querySelectorAll(
      "button, [href], input, select, textarea, [tabindex]:not([tabindex=\"-1\"])"
    );
    const out = [];
    for (let i = 0; i < nodes.length; i += 1) {
      const node = nodes[i];
      if (node.disabled || node.hidden || node.closest("[hidden]")) {
        continue;
      }
      if (node.offsetParent !== null || node.getClientRects().length > 0) {
        out.push(node);
      }
    }
    return out;
  }

  function trapModalTab(e, container) {
    const items = getFocusableElements(container);
    if (items.length === 0) {
      e.preventDefault();
      return;
    }
    const first = items[0];
    const last = items[items.length - 1];
    const active = document.activeElement;
    if (!container.contains(active)) {
      e.preventDefault();
      (e.shiftKey ? last : first).focus();
      return;
    }
    if (e.shiftKey && active === first) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && active === last) {
      e.preventDefault();
      first.focus();
    }
  }

  function findInspectorTriggerFallback(meta) {
    if (!meta || meta.taskId === null || meta.taskId === undefined) {
      return null;
    }
    const idStr = String(meta.taskId);
    const exactBtns = document.querySelectorAll("[data-inspect-task]");
    let fallbackBtn = null;
    for (let i = 0; i < exactBtns.length; i += 1) {
      const btn = exactBtns[i];
      if (btn.getAttribute("data-inspect-task") !== idStr) {
        continue;
      }
      if (btn.closest("[hidden]")) {
        continue;
      }
      if (meta.source && btn.getAttribute("data-inspect-source") === meta.source) {
        return btn;
      }
      if (!fallbackBtn) {
        fallbackBtn = btn;
      }
    }
    return fallbackBtn;
  }

  function openDrawer() {
    lastDrawerTrigger = document.activeElement;
    state.drawerOpen = true;
    dom.navSidebar.classList.add("is-open");
    dom.sidebarBackdrop.hidden = false;
    dom.mobileMenuBtn.setAttribute("aria-expanded", "true");
    syncModalInert();
    dom.sidebarCloseBtn.focus();
  }

  function closeDrawer() {
    const wasOpen = state.drawerOpen;
    state.drawerOpen = false;
    dom.navSidebar.classList.remove("is-open");
    dom.sidebarBackdrop.hidden = true;
    dom.mobileMenuBtn.setAttribute("aria-expanded", "false");
    syncModalInert();
    if (wasOpen && lastDrawerTrigger && lastDrawerTrigger.isConnected && typeof lastDrawerTrigger.focus === "function") {
      lastDrawerTrigger.focus();
      lastDrawerTrigger = null;
    }
  }

  function openInspector(taskId, triggerEl) {
    if (!state.inspectorOpen) {
      const activeEl = triggerEl || document.activeElement;
      lastInspectorTrigger = activeEl;
      lastInspectorTriggerMeta = {
        taskId: (taskId !== undefined && taskId !== null)
          ? taskId
          : (activeEl && activeEl.getAttribute ? activeEl.getAttribute("data-inspect-task") : null),
        source: activeEl && activeEl.getAttribute ? activeEl.getAttribute("data-inspect-source") : "",
        view: state.activeView
      };
    }
    state.inspectorOpen = true;
    dom.inspectorDrawer.hidden = false;
    dom.inspectorBackdrop.hidden = false;
    syncModalInert();
    if (taskId !== undefined && taskId !== null) {
      selectTask(taskId, false);
    } else {
      renderDetail();
    }
    dom.inspectorCloseBtn.focus();
  }

  function closeInspector() {
    const wasOpen = state.inspectorOpen;
    const savedTrigger = lastInspectorTrigger;
    const savedMeta = lastInspectorTriggerMeta;
    lastInspectorTrigger = null;
    lastInspectorTriggerMeta = null;
    state.inspectorOpen = false;
    dom.inspectorDrawer.hidden = true;
    dom.inspectorBackdrop.hidden = true;
    syncModalInert();
    if (!wasOpen) {
      return;
    }
    if (savedTrigger && savedTrigger.isConnected && !savedTrigger.closest("[hidden]") && typeof savedTrigger.focus === "function") {
      savedTrigger.focus();
      return;
    }
    const fallback = findInspectorTriggerFallback(savedMeta);
    if (fallback && typeof fallback.focus === "function") {
      fallback.focus();
    }
  }

  function setActiveView(view) {
    const next = VIEWS.indexOf(view) >= 0 ? view : "chat";
    state.activeView = next;
    dom.topbarTitle.textContent = t(viewTitleKey(next));

    const paneMap = {
      chat: dom.viewChat,
      tasks: dom.viewTasks,
      skills: dom.viewSkills,
      ontology: dom.viewOntology,
      jev: dom.viewJev,
      cua: dom.viewCua,
      items: dom.viewItems,
      orch: dom.viewOrch,
      automations: dom.viewAutomations,
      sessions: dom.viewSessions,
      plugins: dom.viewPlugins,
      tools: dom.viewTools,
      connectors: dom.viewConnectors,
      webhooks: dom.viewWebhooks,
      suggestions: dom.viewSuggestions,
      memory: dom.viewMemory
    };
    const navMap = {
      chat: dom.navChat,
      tasks: dom.navTasks,
      skills: dom.navSkills,
      ontology: dom.navOntology,
      jev: dom.navJev,
      cua: dom.navCua,
      items: dom.navItems,
      orch: dom.navOrch,
      automations: dom.navAutomations,
      sessions: dom.navSessions,
      plugins: dom.navPlugins,
      tools: dom.navTools,
      connectors: dom.navConnectors,
      webhooks: dom.navWebhooks,
      suggestions: dom.navSuggestions,
      memory: dom.navMemory
    };

    for (let i = 0; i < VIEWS.length; i += 1) {
      const k = VIEWS[i];
      const active = k === next;
      paneMap[k].hidden = !active;
      navMap[k].classList.toggle("is-active", active);
      if (active) {
        navMap[k].setAttribute("aria-current", "page");
      } else {
        navMap[k].removeAttribute("aria-current");
      }
    }

    if (window.innerWidth < 1024) {
      closeDrawer();
    }
    state.w3ConfirmKey = null;
    if ((next === "skills" || next === "ontology" || next === "jev" || next === "cua") && state.authenticated) {
      loadEvolveOverview();
    }
    if (next === "jev" && state.authenticated) {
      loadProviders(false);
    }
    if (next === "items" && state.authenticated) {
      loadItemsView();
    }
    if (next === "orch" && state.authenticated) {
      loadOrchView();
    }
    if (next === "automations" && state.authenticated) {
      loadAutomationsView();
    }
    if (next === "sessions" && state.authenticated) {
      loadSessionsView();
    }
    if (next === "plugins" && state.authenticated) {
      loadPluginsView();
    }
    if (next === "tools" && state.authenticated) {
      loadToolsSkillsView();
    }
    if (next === "connectors" && state.authenticated) {
      loadConnectorsView();
    }
    if (next === "webhooks" && state.authenticated) {
      loadWebhooksView();
    }
    if (next === "suggestions" && state.authenticated) {
      loadSuggestionsView();
    }
    if (next === "memory" && state.authenticated) {
      loadMemoryChatsView();
    }
  }

  function switchBot(slug) {
    if (!slug || slug === state.selectedBot) {
      if (window.innerWidth < 1024) {
        closeDrawer();
      }
      return;
    }
    state.selectedBot = slug;
    state.evolveFetchSeq += 1;
    state.evolve = null;
    state.replyParentId = null;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    state.pendingRollbackConfirmKey = null;
    closeCustomPinned();
    state.modeSelectSig = "";
    state.thinkingSelectSig = "";
    syncSelectors();
    syncCodingWorkspaceDefault();
    renderEvolveViews();
    renderThread(true);
    renderTaskList();
    if (window.innerWidth < 1024) {
      closeDrawer();
    }
    state.w3ConfirmKey = null;
    if (state.authenticated) {
      connectSse();
      loadEvolveOverview();
    }
  }

  function renderSidebar() {
    dom.botsCountPill.textContent = String(state.bots.length);
    clearNode(dom.botSwitcher);

    const pendingByBot = new Map();
    state.tasksById.forEach(function (task) {
      if (task && task.state === "needs_confirm") {
        pendingByBot.set(task.bot_slug, (pendingByBot.get(task.bot_slug) || 0) + 1);
      }
    });

    for (let i = 0; i < state.bots.length; i += 1) {
      const bot = state.bots[i];
      const selected = bot.slug === state.selectedBot;
      const btn = el("button", "bot-card" + (selected ? " is-selected" : ""));
      btn.type = "button";
      btn.setAttribute("role", "option");
      btn.setAttribute("aria-selected", selected ? "true" : "false");

      const avatar = el("span", "bot-avatar bot-av-" + (i % 4), botMonogram(bot));
      avatar.setAttribute("aria-hidden", "true");
      btn.appendChild(avatar);

      const body = el("div", "bot-card-body");
      const top = el("div", "bot-card-top");
      top.appendChild(el("span", "bot-card-name", bot.name || bot.slug));
      if (bot.paused) {
        top.appendChild(el("span", "meta-pill is-paused", t("botPaused")));
      }
      body.appendChild(top);
      body.appendChild(el("span", "bot-card-slug", "@" + bot.slug));
      if (bot.description) {
        body.appendChild(el("span", "bot-card-sub", truncate(bot.description, 46)));
      }
      btn.appendChild(body);

      if ((pendingByBot.get(bot.slug) || 0) > 0) {
        const dot = el("span", "bot-pending-dot");
        dot.setAttribute("aria-label", t("statusNeedsConfirm"));
        btn.appendChild(dot);
      }

      btn.addEventListener("click", (function (slug) {
        return function () { switchBot(slug); };
      })(bot.slug));
      dom.botSwitcher.appendChild(btn);
    }

    // Sidebar badges
    const c = state.counts;
    const activeTasksCount = c.queued + c.running + c.needs_confirm;
    if (c.needs_confirm > 0) {
      dom.navTasksBadge.hidden = false;
      dom.navTasksBadge.className = "nav-badge is-confirm";
      dom.navTasksBadge.textContent = String(c.needs_confirm);
    } else if (activeTasksCount > 0) {
      dom.navTasksBadge.hidden = false;
      dom.navTasksBadge.className = "nav-badge";
      dom.navTasksBadge.textContent = String(activeTasksCount);
    } else {
      dom.navTasksBadge.hidden = true;
    }

    const ev = state.evolve;
    const pendingSkills = (ev && ev.skills && Array.isArray(ev.skills.pending_confirm)) ? ev.skills.pending_confirm.length : 0;
    if (pendingSkills > 0) {
      dom.navSkillsBadge.hidden = false;
      dom.navSkillsBadge.className = "nav-badge is-confirm";
      dom.navSkillsBadge.textContent = String(pendingSkills);
    } else {
      dom.navSkillsBadge.hidden = true;
    }

    const onto = ev && ev.ontology ? ev.ontology : null;
    if (onto) {
      dom.navOntologyBadge.hidden = false;
      const halted = onto.drift && onto.drift.drift_halted;
      dom.navOntologyBadge.className = "nav-badge" + (halted ? " is-danger" : "");
      dom.navOntologyBadge.textContent = halted ? "HALT" : ("v" + Number(onto.drift && onto.drift.latest_version || (onto.kg_storage && onto.kg_storage.schema_version) || 1));
    } else {
      dom.navOntologyBadge.hidden = true;
    }

    const jev = ev && ev.jev ? ev.jev : null;
    if (jev && jev.mode) {
      dom.navJevBadge.hidden = false;
      dom.navJevBadge.className = "nav-badge" + (jev.mode !== "off" ? " is-ok" : "");
      dom.navJevBadge.textContent = jev.mode;
    } else {
      dom.navJevBadge.hidden = true;
    }

    const cua = ev && ev.cua ? ev.cua : null;
    if (cua) {
      dom.navCuaBadge.hidden = false;
      dom.navCuaBadge.className = "nav-badge" + (cua.enabled ? " is-ok" : "");
      dom.navCuaBadge.textContent = cua.enabled ? "on" : "off";
    } else {
      dom.navCuaBadge.hidden = true;
    }

    // Active bot footer summary
    clearNode(dom.sidebarBotSummary);
    const activeBot = getSelectedBotObj();
    if (!activeBot) {
      dom.sidebarBotSummary.hidden = true;
      return;
    }
    dom.sidebarBotSummary.hidden = false;
    const addRow = function (label, val) {
      const r = el("div", "summary-row");
      r.appendChild(el("span", "summary-key", label));
      r.appendChild(el("span", "summary-val", val));
      dom.sidebarBotSummary.appendChild(r);
    };
    if (activeBot.access_mode) {
      addRow(t("summaryAccess"), activeBot.access_mode);
    }
    const routeVal = [activeBot.provider, activeBot.model].filter(Boolean).join("/") || "auto";
    addRow(t("summaryRoute"), truncate(routeVal, 24));
    if (activeBot.effective_thinking) {
      addRow(t("summaryThinking"), activeBot.effective_thinking + (activeBot.thinking_source ? " (" + activeBot.thinking_source + ")" : ""));
    }
    if (activeBot.memory_core_lines !== undefined || activeBot.memory_recall_entries !== undefined) {
      addRow(
        t("summaryMemory"),
        Number(activeBot.memory_core_lines || 0) + " " + t("botCore") + " / " + Number(activeBot.memory_recall_entries || 0) + " " + t("botRecall")
      );
    }
    if (state.router && state.router.configured) {
      addRow(t("summaryRouter"), safeStr(state.router.strategy) + " · " + Number(state.router.route_count || 0));
    }
  }

  function renderTopbar() {
    dom.topbarTitle.textContent = t(viewTitleKey(state.activeView));
    const bot = getSelectedBotObj();
    if (bot) {
      dom.topbarBotPill.hidden = false;
      const th = bot.effective_thinking ? " · " + bot.effective_thinking : "";
      dom.topbarBotPill.textContent = "@" + bot.slug + th;
    } else {
      dom.topbarBotPill.hidden = true;
    }

    const pendingSkills = (state.evolve && state.evolve.skills && Array.isArray(state.evolve.skills.pending_confirm))
      ? state.evolve.skills.pending_confirm.length
      : 0;
    const pendingItems = Number(state.itemCounts && state.itemCounts.needs_you || 0);
    const totalNeedsYou = Number(state.counts.needs_confirm || 0) + pendingSkills + pendingItems;
    dom.needsYouBtn.hidden = totalNeedsYou === 0;
    dom.needsYouCount.textContent = String(totalNeedsYou);
    if (dom.navItemsBadge) {
      dom.navItemsBadge.hidden = pendingItems === 0;
      dom.navItemsBadge.textContent = String(pendingItems);
    }
  }

  function getSortedTasks() {
    const list = [];
    state.tasksById.forEach(function (task) {
      list.push(task);
    });
    list.sort(function (a, b) {
      return Number(b.id || 0) - Number(a.id || 0);
    });
    return list;
  }

  function buildConfirmCard(task, compactMode) {
    const card = el("div", "confirm-card");
    const head = el("div", "confirm-card-head");
    const idLine = el("div", "confirm-card-idline");
    idLine.appendChild(el("span", "task-id", "#" + task.id));
    idLine.appendChild(makeStatusPill("needs_confirm"));
    idLine.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(task.bot_slug)));
    if (task.dry_run) {
      idLine.appendChild(el("span", "meta-pill is-dry", "dry-run"));
    }
    head.appendChild(idLine);

    const headActions = el("div", "msg-actions");
    const inspectBtn = el("button", "btn btn-ghost btn-xs", t("viewDetail"));
    inspectBtn.type = "button";
    inspectBtn.setAttribute("data-inspect-task", String(task.id));
    inspectBtn.setAttribute("data-inspect-source", compactMode ? "chat-confirm" : "tasks-confirm");
    inspectBtn.addEventListener("click", function () {
      openInspector(task.id, inspectBtn);
    });
    headActions.appendChild(inspectBtn);

    const isCancelling = state.pendingCancel.has(task.id);
    const cancelBtn = el("button", "btn btn-danger btn-xs", isCancelling ? t("cancelling") : t("cancel"));
    cancelBtn.type = "button";
    cancelBtn.disabled = isCancelling;
    cancelBtn.addEventListener("click", function () {
      cancelTask(task.id);
    });
    headActions.appendChild(cancelBtn);
    head.appendChild(headActions);
    card.appendChild(head);

    const qText = task.confirm_question || t("needsConfirmHint");
    card.appendChild(el("div", "confirm-question", qText));
    const ctxText = truncate(task.title || task.prompt, 150);
    if (!compactMode && ctxText && qText.toLowerCase().indexOf(ctxText.toLowerCase()) < 0) {
      card.appendChild(el("div", "confirm-context", ctxText));
    }

    const choicesWrap = el("div", "confirm-choices");
    const options = Array.isArray(task.confirm_options) ? task.confirm_options : [];
    const busy = state.pendingConfirm.has(task.id);
    for (let idx = 0; idx < options.length; idx += 1) {
      const label = safeStr(options[idx]);
      const isCancelOpt = options.length >= 2 && idx === options.length - 1 && /cancel|취소/i.test(label);
      let choiceClass = "confirm-choice-btn ";
      if (idx === 0) {
        choiceClass += "is-primary-choice";
      } else if (isCancelOpt || (options.length >= 3 && idx === options.length - 1)) {
        choiceClass += "is-danger-choice";
      } else {
        choiceClass += "is-neutral-choice";
      }
      const btn = el("button", choiceClass);
      btn.type = "button";
      btn.disabled = busy;
      // 1-based visual label matching CLI `tasks confirm <id> 1`, while API receives 0-based choice_index
      btn.appendChild(el("span", "choice-idx", "[" + (idx + 1) + "]"));
      btn.appendChild(document.createTextNode(busy ? t("confirming") : label));
      btn.addEventListener("click", (function (taskId, choiceIndex) {
        return function () { confirmTask(taskId, choiceIndex); };
      })(task.id, idx));
      choicesWrap.appendChild(btn);
    }
    card.appendChild(choicesWrap);
    return card;
  }

  function resolveComposerParentId() {
    const bot = getSelectedBotObj();
    if (!bot) {
      return null;
    }
    const resetAfter = Number(bot.reset_after_task_id || 0);
    if (state.replyParentId !== null) {
      const explicitTask = state.tasksById.get(state.replyParentId);
      if (explicitTask && explicitTask.bot_slug === bot.slug && Number(explicitTask.id || 0) > resetAfter) {
        return explicitTask.id;
      }
      return null;
    }
    const cutoff = Math.max(resetAfter, Number(state.parentClearedAfterId || 0));
    let latest = null;
    state.tasksById.forEach(function (task) {
      if (task && task.bot_slug === bot.slug && task.state === "done" && Number(task.id || 0) > cutoff) {
        if (!latest || Number(task.id) > Number(latest.id)) {
          latest = task;
        }
      }
    });
    return latest ? latest.id : null;
  }

  function renderComposerParentBar() {
    const parentId = resolveComposerParentId();
    if (parentId === null) {
      dom.composerParentBar.hidden = true;
      dom.composerParentLabel.textContent = "";
      return;
    }
    dom.composerParentBar.hidden = false;
    dom.composerParentLabel.textContent = "↳ " + t("parentContinuing") + parentId;
  }

  function renderThread(forceScrollBottom) {
    const bot = getSelectedBotObj();
    const scrollEl = dom.threadScroll;
    const prevGap = scrollEl.scrollHeight - scrollEl.scrollTop - scrollEl.clientHeight;
    const wasNearBottom = prevGap < 96;

    // Inline Needs you banner inside Chat
    const pendingForBot = getSortedTasks().filter(function (task) {
      return task.state === "needs_confirm" && (!bot || task.bot_slug === bot.slug);
    });
    const pendingOther = getSortedTasks().filter(function (task) {
      return task.state === "needs_confirm" && bot && task.bot_slug !== bot.slug;
    });
    const bannerTasks = pendingForBot.length > 0 ? pendingForBot : pendingOther;
    clearNode(dom.chatConfirmBanner);
    if (bannerTasks.length === 0) {
      dom.chatConfirmBanner.hidden = true;
    } else {
      dom.chatConfirmBanner.hidden = false;
      const inner = el("div", "inline-confirm-inner");
      const maxCards = window.innerWidth <= 680 ? 1 : 2;
      for (let i = 0; i < Math.min(bannerTasks.length, maxCards); i += 1) {
        inner.appendChild(buildConfirmCard(bannerTasks[i], true));
      }
      if (bannerTasks.length > maxCards) {
        const moreBar = el("div", "inline-confirm-more-bar");
        const remaining = bannerTasks.length - maxCards;
        const moreBtn = el(
          "button",
          "btn btn-confirm btn-xs",
          t("inlineConfirmMorePrefix") + remaining + t("inlineConfirmMoreSuffix")
        );
        moreBtn.type = "button";
        moreBtn.addEventListener("click", function () {
          state.filter = "needs_confirm";
          setActiveView("tasks");
          renderTaskList();
        });
        moreBar.appendChild(moreBtn);
        inner.appendChild(moreBar);
      }
      dom.chatConfirmBanner.appendChild(inner);
    }

    clearNode(dom.threadHeaderMeta);
    clearNode(dom.threadList);
    if (!bot) {
      dom.threadList.appendChild(el("div", "empty-state", t("toastNoBot")));
      renderComposerParentBar();
      return;
    }

    const resetAfter = Number(bot.reset_after_task_id || 0);
    const turns = [];
    state.tasksById.forEach(function (task) {
      if (task.bot_slug === bot.slug && Number(task.id || 0) > resetAfter) {
        turns.push(task);
      }
    });
    turns.sort(function (a, b) {
      return Number(a.id || 0) - Number(b.id || 0);
    });

    const leftMeta = el("span", "", (bot.name || bot.slug) + " (@" + bot.slug + ") · " + (bot.description || ""));
    const rightParts = [turns.length + " " + t("threadCountSuffix")];
    if (resetAfter > 0) {
      rightParts.push(t("threadResetHint") + resetAfter);
    }
    dom.threadHeaderMeta.appendChild(leftMeta);
    dom.threadHeaderMeta.appendChild(el("span", "task-time", rightParts.join(" · ")));

    if (turns.length === 0) {
      dom.threadList.appendChild(el("div", "empty-state", t("threadEmpty")));
      renderComposerParentBar();
      return;
    }

    for (let i = 0; i < turns.length; i += 1) {
      const task = turns[i];
      const turn = el("div", "thread-turn");

      // User prompt bubble
      const userRow = el("div", "msg-row is-user");
      const userBubble = el("div", "msg-bubble");
      const userHead = el("div", "msg-head");
      userHead.appendChild(el("span", "msg-author", t("youLabel")));
      userHead.appendChild(el("span", "task-id", "#" + task.id));
      if (task.parent_task_id) {
        userHead.appendChild(el("span", "meta-pill", "↳ #" + task.parent_task_id));
      }
      userHead.appendChild(el("span", "task-time", formatTimestamp(task.created_at, true)));
      userBubble.appendChild(userHead);
      const stripVisualDirectives = function (raw) {
        return safeStr(raw)
          .split("\n")
          .filter(function (line) {
            const tr = line.trim();
            return !(tr.indexOf("::jeo-visual{") === 0 && tr.charAt(tr.length - 1) === "}");
          })
          .join("\n")
          .trim();
      };
      const userPromptClean = stripVisualDirectives(task.prompt || task.title);
      userBubble.appendChild(el("div", "msg-body", userPromptClean || safeStr(task.title)));
      userRow.appendChild(userBubble);
      turn.appendChild(userRow);

      // Assistant bubble
      const botRow = el("div", "msg-row is-assistant" + (task.id === state.selectedTaskId ? " is-selected" : ""));
      const botBubble = el("div", "msg-bubble");
      const botHead = el("div", "msg-head");
      botHead.appendChild(el("span", "msg-author", "@" + task.bot_slug));
      botHead.appendChild(makeStatusPill(task.state));
      if (task.dry_run) {
        botHead.appendChild(el("span", "meta-pill is-dry", "dry-run"));
      }
      botBubble.appendChild(botHead);

      if (task.result_text) {
        const rawText = safeStr(task.result_text);
        const strippedText = stripVisualDirectives(rawText);
        if (strippedText) {
          botBubble.appendChild(el("div", "msg-body", strippedText));
        }
        if (rawText.indexOf("::jeo-visual{") >= 0) {
          mountInlineVisualsForBubble(botBubble, task);
        }
      } else if (task.state === "queued") {
        botBubble.appendChild(el("div", "msg-body is-muted", t("waitingQueued")));
      } else if (task.state === "running") {
        const msg = task.stage ? t("waitingStagePrefix") + task.stage : t("waitingRunning");
        botBubble.appendChild(el("div", "msg-body is-muted", msg));
      } else if (task.state === "cancelled" && !task.error_text) {
        botBubble.appendChild(el("div", "msg-body is-muted", t("statusCancelled")));
      }

      if (task.state === "needs_confirm") {
        botBubble.appendChild(el("div", "msg-confirm-note", task.confirm_question || t("needsConfirmHint")));
      }
      if (task.error_text) {
        botBubble.appendChild(el("div", "msg-error", safeStr(task.error_text)));
      }

      const footer = el("div", "msg-footer");
      const meta = el("div", "msg-meta");
      const routeText = routeBadgeText(task);
      if (routeText) {
        meta.appendChild(el("span", "meta-pill", truncate(routeText, 38)));
      }
      const thinkText = thinkingBadgeText(task);
      if (thinkText) {
        meta.appendChild(el("span", "meta-pill is-thinking", thinkText));
      }
      if (typeof task.fallback_count === "number" && task.fallback_count > 0) {
        meta.appendChild(el("span", "meta-pill is-fallback", "↺" + task.fallback_count));
      }
      const latText = formatLatency(task.latency_ms);
      if (latText) {
        meta.appendChild(el("span", "meta-pill is-latency", latText));
      }
      footer.appendChild(meta);

      const actions = el("div", "msg-actions");
      const replyBtn = el("button", "btn btn-ghost btn-xs", t("replyTurn"));
      replyBtn.type = "button";
      replyBtn.addEventListener("click", (function (taskId) {
        return function () {
          state.replyParentId = taskId;
          state.parentCleared = false;
          state.parentClearedAfterId = 0;
          renderComposerParentBar();
          dom.promptInput.focus();
        };
      })(task.id));
      actions.appendChild(replyBtn);

      const inspectBtn = el("button", "btn btn-ghost btn-xs", t("viewDetail"));
      inspectBtn.type = "button";
      inspectBtn.setAttribute("data-inspect-task", String(task.id));
      inspectBtn.setAttribute("data-inspect-source", "chat");
      inspectBtn.addEventListener("click", (function (taskId, btnEl) {
        return function () { openInspector(taskId, btnEl); };
      })(task.id, inspectBtn));
      actions.appendChild(inspectBtn);
      footer.appendChild(actions);

      botBubble.appendChild(footer);
      botRow.appendChild(botBubble);
      turn.appendChild(botRow);
      dom.threadList.appendChild(turn);
    }

    renderComposerParentBar();
    if (forceScrollBottom || wasNearBottom) {
      window.requestAnimationFrame(function () {
        scrollEl.scrollTop = scrollEl.scrollHeight;
      });
    }
  }

  function renderTasksKpiBar() {
    const c = state.counts;
    const total = c.queued + c.running + c.needs_confirm + c.done + c.failed + c.cancelled;
    const botCount = getSortedTasks().filter(function (task) { return task.bot_slug === state.selectedBot; }).length;
    dom.taskTotalPill.textContent = String(total);

    const specs = [
      ["all", t("filterAll"), total, ""],
      ["needs_confirm", t("filterNeedsConfirm"), c.needs_confirm, "is-confirm"],
      ["running", t("filterRunning"), c.running, "is-running"],
      ["queued", t("filterQueued"), c.queued, ""],
      ["done", t("filterDone"), c.done, "is-done"],
      ["failed", t("filterFailed"), c.failed, "is-failed"],
      ["cancelled", t("filterCancelled"), c.cancelled, ""],
      ["bot", t("filterBot"), botCount, ""]
    ];

    clearNode(dom.tasksKpiBar);
    for (let i = 0; i < specs.length; i += 1) {
      const sp = specs[i];
      const active = state.filter === sp[0];
      const cls = "kpi-filter-btn" + (sp[3] ? " " + sp[3] : "") + (sp[2] > 0 ? " is-nonzero" : "") + (active ? " is-active" : "");
      const btn = el("button", cls);
      btn.type = "button";
      btn.setAttribute("role", "tab");
      btn.setAttribute("aria-selected", active ? "true" : "false");
      btn.appendChild(el("span", "kpi-filter-label", sp[1]));
      btn.appendChild(el("span", "kpi-filter-val", String(sp[2])));
      btn.addEventListener("click", (function (filterKey) {
        return function () {
          state.filter = filterKey;
          renderTaskList();
        };
      })(sp[0]));
      dom.tasksKpiBar.appendChild(btn);
    }
  }

  function matchesFilter(task) {
    if (state.filter === "needs_confirm") return task.state === "needs_confirm";
    if (state.filter === "running") return task.state === "running";
    if (state.filter === "queued") return task.state === "queued";
    if (state.filter === "done") return task.state === "done";
    if (state.filter === "failed") return task.state === "failed";
    if (state.filter === "cancelled") return task.state === "cancelled";
    if (state.filter === "bot") return task.bot_slug === state.selectedBot;
    return true;
  }

  function matchesSearch(task) {
    const q = state.searchQuery.trim().toLowerCase();
    if (!q) return true;
    const hay = [
      "#" + task.id,
      safeStr(task.bot_slug),
      "@" + safeStr(task.bot_slug),
      safeStr(task.title),
      safeStr(task.prompt),
      safeStr(task.provider),
      safeStr(task.model),
      safeStr(task.state)
    ].join(" ").toLowerCase();
    return hay.indexOf(q) >= 0;
  }

  function renderTaskList() {
    renderTasksKpiBar();

    const allSorted = getSortedTasks();
    const pending = allSorted.filter(function (task) { return task.state === "needs_confirm"; });
    clearNode(dom.tasksConfirmList);
    if (pending.length === 0) {
      dom.tasksConfirmSection.hidden = true;
    } else {
      dom.tasksConfirmSection.hidden = false;
      dom.confirmSectionCount.textContent = String(pending.length);
      for (let i = 0; i < pending.length; i += 1) {
        dom.tasksConfirmList.appendChild(buildConfirmCard(pending[i], false));
      }
    }

    const filtered = allSorted.filter(function (task) {
      return matchesFilter(task) && matchesSearch(task);
    });
    clearNode(dom.taskList);
    if (filtered.length === 0) {
      dom.taskList.appendChild(el("div", "empty-state", t("emptyTasks")));
      return;
    }

    for (let i = 0; i < filtered.length; i += 1) {
      const task = filtered[i];
      const row = el("div", "task-row");
      row.setAttribute("role", "listitem");
      if (task.id === state.selectedTaskId && state.inspectorOpen) {
        row.classList.add("is-selected");
      }
      if (task.state === "needs_confirm") row.classList.add("is-needs-confirm");
      else if (task.state === "running") row.classList.add("is-running");
      else if (task.state === "failed") row.classList.add("is-failed");

      const main = el("div", "task-row-main");
      const top = el("div", "task-row-top");
      top.appendChild(el("span", "task-id", "#" + task.id));
      top.appendChild(makeStatusPill(task.state));
      top.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(task.bot_slug)));
      if (task.dry_run) {
        top.appendChild(el("span", "meta-pill is-dry", "dry-run"));
      }
      if (task.parent_task_id) {
        top.appendChild(el("span", "meta-pill", "↳ #" + task.parent_task_id));
      }
      main.appendChild(top);

      main.appendChild(el("div", "task-row-title", truncate(task.title || task.prompt || t("untitledTask"), 120)));

      const meta = el("div", "task-row-meta");
      const routeText = routeBadgeText(task);
      if (routeText) {
        meta.appendChild(el("span", "meta-pill", truncate(routeText, 38)));
      }
      const thinkText = thinkingBadgeText(task);
      if (thinkText) {
        meta.appendChild(el("span", "meta-pill is-thinking", thinkText));
      }
      if (typeof task.fallback_count === "number" && task.fallback_count > 0) {
        meta.appendChild(el("span", "meta-pill is-fallback", "↺" + task.fallback_count));
      }
      const latText = formatLatency(task.latency_ms);
      if (latText) {
        meta.appendChild(el("span", "meta-pill is-latency", latText));
      }
      meta.appendChild(el("span", "task-time", formatTimestamp(task.updated_at || task.created_at, false)));
      main.appendChild(meta);
      row.appendChild(main);

      const side = el("div", "task-row-side");
      const inspectBtn = el("button", "btn btn-ghost btn-sm", t("viewDetail"));
      inspectBtn.type = "button";
      inspectBtn.setAttribute("data-inspect-task", String(task.id));
      inspectBtn.setAttribute("data-inspect-source", "tasks");
      inspectBtn.addEventListener("click", (function (taskId, btnEl) {
        return function () { openInspector(taskId, btnEl); };
      })(task.id, inspectBtn));
      side.appendChild(inspectBtn);

      if (!isTerminalState(task.state)) {
        const isCancelling = state.pendingCancel.has(task.id);
        const cancelBtn = el("button", "btn btn-danger btn-sm", isCancelling ? t("cancelling") : t("cancel"));
        cancelBtn.type = "button";
        cancelBtn.disabled = isCancelling;
        cancelBtn.addEventListener("click", (function (taskId) {
          return function () { cancelTask(taskId); };
        })(task.id));
        side.appendChild(cancelBtn);
      }
      row.appendChild(side);
      dom.taskList.appendChild(row);
    }
  }

  function addKv(grid, label, value, asButtonHandler) {
    if (value === null || value === undefined || value === "") {
      return;
    }
    const card = el("div", "kv-card");
    card.appendChild(el("span", "kv-label", label));
    if (asButtonHandler) {
      const btn = el("button", "kv-link", safeStr(value));
      btn.type = "button";
      btn.addEventListener("click", asButtonHandler);
      card.appendChild(btn);
    } else {
      card.appendChild(el("span", "kv-value", safeStr(value)));
    }
    grid.appendChild(card);
  }

  function formatPayloadJson(raw) {
    if (raw === null || raw === undefined || raw === "") {
      return "";
    }
    if (typeof raw === "object") {
      try {
        const str = JSON.stringify(raw, null, 2);
        return str === "{}" || str === "[]" ? "" : str;
      } catch (_err) {
        return "";
      }
    }
    const trimmed = safeStr(raw).trim();
    if (!trimmed || trimmed === "{}" || trimmed === "[]" || trimmed === "null") {
      return "";
    }
    try {
      const parsed = JSON.parse(trimmed);
      if (parsed === null || typeof parsed === "undefined") {
        return "";
      }
      const pretty = JSON.stringify(parsed, null, 2);
      return pretty === "{}" || pretty === "[]" ? "" : pretty;
    } catch (_err) {
      return trimmed;
    }
  }

  function renderDetail() {
    const id = state.selectedTaskId;
    if (id === null || !state.tasksById.has(id)) {
      dom.inspectorHeaderId.textContent = "";
      dom.detailEmpty.hidden = false;
      dom.detailContent.hidden = true;
      clearNode(dom.detailContent);
      return;
    }

    const task = state.tasksById.get(id);
    dom.inspectorHeaderId.textContent = "#" + task.id + " · @" + safeStr(task.bot_slug);
    dom.detailEmpty.hidden = true;
    dom.detailContent.hidden = false;
    clearNode(dom.detailContent);

    const head = el("div", "detail-head");
    const headMain = el("div", "detail-head-main");
    const badges = el("div", "detail-head-badges");
    badges.appendChild(el("span", "task-id", "#" + task.id));
    badges.appendChild(makeStatusPill(task.state));
    badges.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(task.bot_slug)));
    if (task.dry_run) {
      badges.appendChild(el("span", "meta-pill is-dry", "dry-run"));
    }
    if (typeof task.fallback_count === "number" && task.fallback_count > 0) {
      badges.appendChild(el("span", "meta-pill is-fallback", "↺" + task.fallback_count));
    }
    headMain.appendChild(badges);
    headMain.appendChild(el("h3", "detail-heading", safeStr(task.title || truncate(task.prompt, 120))));
    head.appendChild(headMain);

    if (!isTerminalState(task.state)) {
      const pending = state.pendingCancel.has(task.id);
      const cancelBtn = el("button", "btn btn-danger btn-sm", pending ? t("cancelling") : t("cancel"));
      cancelBtn.type = "button";
      cancelBtn.disabled = pending;
      cancelBtn.addEventListener("click", function () {
        cancelTask(task.id);
      });
      head.appendChild(cancelBtn);
    }
    dom.detailContent.appendChild(head);

    const grid = el("div", "detail-grid");
    addKv(grid, t("fieldMode"), task.mode);
    addKv(grid, t("fieldDryRun"), task.dry_run ? t("yes") : t("no"));
    addKv(grid, t("fieldRoute"), [task.provider, task.model].filter(Boolean).join("/") || "—");
    addKv(grid, t("fieldRouteSummary"), task.route_summary);
    addKv(grid, t("fieldReqThinking"), task.requested_thinking);
    addKv(grid, t("fieldEffThinking"), task.effective_thinking);
    addKv(grid, t("fieldStage"), task.stage);
    if (typeof task.fallback_count === "number") {
      addKv(grid, t("fieldFallbacks"), String(task.fallback_count));
    }
    const latText = formatLatency(task.latency_ms);
    if (latText) {
      addKv(grid, t("fieldLatency"), latText);
    }
    if (task.parent_task_id !== null && task.parent_task_id !== undefined && task.parent_task_id !== "") {
      const parentId = Number(task.parent_task_id);
      const hasParent = Number.isFinite(parentId) && state.tasksById.has(parentId);
      addKv(grid, t("fieldParent"), "#" + task.parent_task_id, hasParent ? function () {
        openInspector(parentId);
      } : null);
    }
    addKv(grid, t("fieldCreated"), formatTimestamp(task.created_at, false));
    if (task.started_at) addKv(grid, t("fieldStarted"), formatTimestamp(task.started_at, false));
    if (task.finished_at) addKv(grid, t("fieldFinished"), formatTimestamp(task.finished_at, false));
    else if (task.updated_at) addKv(grid, t("fieldUpdated"), formatTimestamp(task.updated_at, false));
    dom.detailContent.appendChild(grid);

    if (task.thinking_note) {
      const noteSec = el("div", "detail-section");
      noteSec.appendChild(el("h4", "detail-section-title", t("secThinkingNote")));
      noteSec.appendChild(el("div", "detail-note", safeStr(task.thinking_note)));
      dom.detailContent.appendChild(noteSec);
    }

    if (task.confirm_question || (Array.isArray(task.confirm_options) && task.confirm_options.length > 0)) {
      const cSec = el("div", "detail-section");
      cSec.appendChild(el("h4", "detail-section-title", t("secConfirm")));
      const cBox = el("div", "detail-confirm-box");
      if (task.confirm_question) {
        cBox.appendChild(el("div", "confirm-question", safeStr(task.confirm_question)));
      }
      if (task.state === "needs_confirm" && Array.isArray(task.confirm_options) && task.confirm_options.length > 0) {
        const busy = state.pendingConfirm.has(task.id);
        const choices = el("div", "confirm-choices");
        for (let i = 0; i < task.confirm_options.length; i += 1) {
          const label = safeStr(task.confirm_options[i]);
          const isCancelOpt = task.confirm_options.length >= 2 && i === task.confirm_options.length - 1 && /cancel|취소/i.test(label);
          const btn = el("button", "confirm-choice-btn " + (i === 0 ? "is-primary-choice" : (isCancelOpt ? "is-danger-choice" : "is-neutral-choice")));
          btn.type = "button";
          btn.disabled = busy;
          btn.appendChild(el("span", "choice-idx", "[" + (i + 1) + "]"));
          btn.appendChild(document.createTextNode(busy ? t("confirming") : label));
          btn.addEventListener("click", (function (taskId, choiceIndex) {
            return function () { confirmTask(taskId, choiceIndex); };
          })(task.id, i));
          choices.appendChild(btn);
        }
        cBox.appendChild(choices);
      } else if (task.confirm_choice_index !== null && task.confirm_choice_index !== undefined) {
        const idx0 = Number(task.confirm_choice_index);
        const label = task.confirm_choice_label ||
          (Array.isArray(task.confirm_options) ? task.confirm_options[idx0] : "");
        cBox.appendChild(el(
          "div",
          "msg-body",
          t("choiceSelected") + ": [" + (idx0 + 1) + "] " + safeStr(label)
        ));
      }
      cSec.appendChild(cBox);
      dom.detailContent.appendChild(cSec);
    }

    const promptSec = el("div", "detail-section");
    promptSec.appendChild(el("h4", "detail-section-title", t("secPrompt")));
    promptSec.appendChild(el("pre", "code-block is-text", safeStr(task.prompt)));
    dom.detailContent.appendChild(promptSec);

    if (task.result_text) {
      const resSec = el("div", "detail-section");
      resSec.appendChild(el("h4", "detail-section-title", t("secResult")));
      resSec.appendChild(el("pre", "code-block is-text", safeStr(task.result_text)));
      dom.detailContent.appendChild(resSec);
    }

    if (task.error_text) {
      const errSec = el("div", "detail-section");
      errSec.appendChild(el("h4", "detail-section-title", t("secError")));
      errSec.appendChild(el("pre", "code-block is-error", safeStr(task.error_text)));
      dom.detailContent.appendChild(errSec);
    }

    const evtSec = el("div", "detail-section");
    evtSec.appendChild(el("h4", "detail-section-title", t("secEvents")));
    const events = state.taskEventsById.get(task.id) || [];
    if (events.length === 0) {
      evtSec.appendChild(el("div", "empty-state", t("detailNoEvents")));
    } else {
      const timeline = el("div", "timeline-list");
      for (let i = 0; i < events.length; i += 1) {
        const evt = events[i];
        const kind = safeStr(evt.event_kind || "event");
        const item = el("div", "timeline-item is-" + kind.replace(/[^a-z0-9_-]/gi, ""));
        const tHead = el("div", "timeline-head");
        const tLeft = el("div", "timeline-head-left");
        tLeft.appendChild(el("span", "timeline-kind", kind));
        if (evt.stage) {
          tLeft.appendChild(el("span", "meta-pill", evt.stage));
        }
        tHead.appendChild(tLeft);
        tHead.appendChild(el("span", "timeline-time", formatTimestamp(evt.created_at, false)));
        item.appendChild(tHead);
        if (evt.message) {
          item.appendChild(el("div", "timeline-msg", safeStr(evt.message)));
        }
        const prettyPayload = formatPayloadJson(evt.payload_json);
        if (prettyPayload) {
          item.appendChild(el("pre", "timeline-payload", prettyPayload));
        }
        timeline.appendChild(item);
      }
      evtSec.appendChild(timeline);
    }
    dom.detailContent.appendChild(evtSec);
  }

  function makeStatCard(label, value, note, toneClass, smallValue) {
    const card = el("div", "stat-card" + (toneClass ? " " + toneClass : ""));
    card.appendChild(el("span", "stat-card-label", label));
    card.appendChild(el("span", "stat-card-value" + (smallValue ? " is-sm" : ""), safeStr(value)));
    if (note) {
      card.appendChild(el("span", "stat-card-note", safeStr(note)));
    }
    return card;
  }

  function renderSkillsView(ev) {
    clearNode(dom.skillsKpiBar);
    clearNode(dom.skillsContent);

    if (!ev || ev.error) {
      dom.skillsBotPill.hidden = true;
      dom.skillsContent.appendChild(el("div", "empty-state", ev && ev.error ? safeStr(ev.error) : t("evolveEmpty")));
      return;
    }

    dom.skillsBotPill.hidden = !ev.bot;
    dom.skillsBotPill.textContent = ev.bot ? "@" + safeStr(ev.bot) : "";

    const skills = ev.skills || { pending_confirm: [], quarantined: [], all_skills: [] };
    const pending = Array.isArray(skills.pending_confirm) ? skills.pending_confirm : [];
    const quarantined = Array.isArray(skills.quarantined) ? skills.quarantined : [];
    const allSkills = Array.isArray(skills.all_skills) ? skills.all_skills : [];
    const activeCount = allSkills.filter(function (s) { return s.state === "active"; }).length;

    dom.skillsKpiBar.appendChild(makeStatCard(t("evolvePending"), pending.length, "", pending.length > 0 ? "is-confirm" : ""));
    dom.skillsKpiBar.appendChild(makeStatCard(t("evolveQuarantined"), quarantined.length, "", ""));
    dom.skillsKpiBar.appendChild(makeStatCard(t("evolveAllSkills"), allSkills.length, activeCount + " " + t("evolveActiveSuffix"), "is-accent"));

    if (pending.length === 0 && quarantined.length === 0) {
      dom.skillsContent.appendChild(el("div", "empty-state", t("evolveNoSkills")));
    } else {
      if (pending.length > 0) {
        dom.skillsContent.appendChild(el("h3", "section-label", t("evolvePending")));
        for (let i = 0; i < pending.length; i += 1) {
          const cardData = pending[i];
          const rec = cardData.record || {};
          const insp = cardData.inspection || {};
          const evalRun = cardData.eval || null;
          const checkPrefix = "decision:" + safeStr(rec.bot_slug) + ":" + safeStr(rec.name) + ":";
          const checkKey = checkPrefix + safeStr(rec.content_sha256);
          state.evolveOwnerChecks.forEach(function (_v, k) {
            if (k.indexOf(checkPrefix) === 0 && k !== checkKey) {
              state.evolveOwnerChecks.delete(k);
            }
          });

          const card = el("div", "glass-card is-confirm");
          const head = el("div", "card-head");
          const titleWrap = el("div", "confirm-card-idline");
          titleWrap.appendChild(el("h4", "card-title", safeStr(rec.name)));
          titleWrap.appendChild(el("span", "meta-pill", safeStr(rec.confirm_intent || "needs_confirm")));
          titleWrap.appendChild(el("span", "meta-pill", t("evolveGrace") + ": " + Number(cardData.quarantine_grace_days_elapsed || 0) + "/" + Number(cardData.quarantine_grace_min_days || 14) + "d"));
          head.appendChild(titleWrap);
          if (evalRun && typeof evalRun.passed === "boolean") {
            head.appendChild(el("span", "badge " + (evalRun.passed ? "badge-live" : "badge-danger"), evalRun.passed ? t("evolveEvalPass") : t("evolveEvalFail")));
          }
          card.appendChild(head);

          if (rec.description) {
            card.appendChild(el("div", "confirm-context", safeStr(rec.description)));
          }

          if (evalRun) {
            const bars = el("div", "metric-bars");
            const d3Bps = Number(evalRun.d3_stage2_preserved_bps || 0);
            const rubricBps = Number(evalRun.rubric_score_bps || 0);
            const deltaBps = Number(evalRun.comparative_delta_bps || 0);

            const makeMetric = function (lbl, valText, pctVal, tone) {
              const item = el("div", "metric-bar-item");
              const mHead = el("div", "metric-bar-head");
              mHead.appendChild(el("span", "metric-bar-label", lbl));
              mHead.appendChild(el("span", "metric-bar-val", valText));
              item.appendChild(mHead);
              item.appendChild(makeMeter(pctVal, 100, tone, lbl));
              return item;
            };
            bars.appendChild(makeMetric(t("evolveEvalD3"), (d3Bps / 100).toFixed(1) + "% (" + d3Bps + " bps)", d3Bps / 100, "is-ok"));
            bars.appendChild(makeMetric(t("evolveEvalRubric"), (rubricBps / 100).toFixed(1) + "% (" + rubricBps + " bps)", rubricBps / 100, rubricBps >= 8000 ? "is-ok" : "is-warn"));
            bars.appendChild(makeMetric(t("evolveEvalDelta"), (deltaBps >= 0 ? "+" : "") + deltaBps + " bps", Math.max(0, Math.min(100, 50 + deltaBps / 20)), deltaBps >= 0 ? "" : "is-danger"));
            card.appendChild(bars);
          }

          if (rec.content_sha256) {
            card.appendChild(makeHashPill(rec.content_sha256, t("evolveHashSha")));
          }
          if (evalRun && evalRun.jev_receipt_sha256) {
            card.appendChild(makeHashPill(evalRun.jev_receipt_sha256, t("evolveHashReceipt")));
          }
          if (insp.on_disk_sha256 && insp.on_disk_sha256 !== rec.content_sha256) {
            card.appendChild(el("span", "badge badge-danger", t("evolveHashMismatch")));
          }

          const findings = Array.isArray(insp.lint_findings) ? insp.lint_findings : [];
          if (findings.length > 0) {
            card.appendChild(el("div", "hash-label", t("evolveLintFindings") + " (" + findings.length + ")"));
            const ul = el("ul", "lint-list");
            for (let f = 0; f < findings.length; f += 1) {
              ul.appendChild(el("li", "", safeStr(findings[f])));
            }
            card.appendChild(ul);
          }

          const cbLabel = el("label", "checkbox-label");
          const cb = el("input");
          cb.type = "checkbox";
          cb.checked = Boolean(state.evolveOwnerChecks.get(checkKey));
          cb.addEventListener("change", (function (k, box) {
            return function () { state.evolveOwnerChecks.set(k, box.checked); };
          })(checkKey, cb));
          cbLabel.appendChild(cb);
          cbLabel.appendChild(el("span", "", t("evolveOwnerConfirm")));
          card.appendChild(cbLabel);

          const actions = el("div", "skill-actions");
          const busy = state.evolveBusy.has(checkKey);
          const intent = safeStr(rec.confirm_intent);
          const approveAllowed = intent === "permanent_retire"
            ? cardData.can_approve_retire !== false
            : cardData.can_approve_promote !== false;

          [["approve", "evolveApprove", "btn-primary"], ["reject", "evolveReject", "btn-danger"], ["defer", "evolveDefer", "btn-ghost"]].forEach(function (spec) {
            const btn = el("button", "btn " + spec[2] + " btn-sm", t(spec[1]));
            btn.type = "button";
            btn.disabled = busy || (spec[0] === "approve" && !approveAllowed);
            btn.addEventListener("click", (function (bSlug, sName, sha, act, k) {
              return function () { submitSkillDecision(bSlug, sName, sha, act, k); };
            })(safeStr(rec.bot_slug), safeStr(rec.name), safeStr(rec.content_sha256), spec[0], checkKey));
            actions.appendChild(btn);
          });
          card.appendChild(actions);
          dom.skillsContent.appendChild(card);
        }
      }

      if (quarantined.length > 0) {
        dom.skillsContent.appendChild(el("h3", "section-label", t("evolveQuarantined")));
        for (let i = 0; i < quarantined.length; i += 1) {
          const q = quarantined[i];
          const rec = q.record || {};
          const batchId = safeStr(rec.quarantine_batch_id);
          const checkPrefix = "restore:" + safeStr(rec.bot_slug) + ":" + batchId + ":";
          const checkKey = checkPrefix + safeStr(rec.content_sha256);
          state.evolveOwnerChecks.forEach(function (_v, k) {
            if (k.indexOf(checkPrefix) === 0 && k !== checkKey) {
              state.evolveOwnerChecks.delete(k);
            }
          });

          const card = el("div", "glass-card");
          const head = el("div", "card-head");
          head.appendChild(el("h4", "card-title", safeStr(rec.name)));
          head.appendChild(el("span", "meta-pill", batchId || "quarantined"));
          card.appendChild(head);
          if (rec.content_sha256) {
            card.appendChild(makeHashPill(rec.content_sha256, t("evolveHashSha")));
          }

          const cbLabel = el("label", "checkbox-label");
          const cb = el("input");
          cb.type = "checkbox";
          cb.checked = Boolean(state.evolveOwnerChecks.get(checkKey));
          cb.addEventListener("change", (function (k, box) {
            return function () { state.evolveOwnerChecks.set(k, box.checked); };
          })(checkKey, cb));
          cbLabel.appendChild(cb);
          cbLabel.appendChild(el("span", "", t("evolveOwnerConfirm")));
          card.appendChild(cbLabel);

          const actions = el("div", "skill-actions");
          const btn = el("button", "btn btn-primary btn-sm", t("evolveRestore"));
          btn.type = "button";
          btn.disabled = !batchId || state.evolveBusy.has(checkKey);
          btn.addEventListener("click", (function (bSlug, bId, sha, k) {
            return function () { submitSkillRestore(bSlug, bId, sha, k); };
          })(safeStr(rec.bot_slug), batchId, safeStr(rec.content_sha256), checkKey));
          actions.appendChild(btn);
          card.appendChild(actions);
          dom.skillsContent.appendChild(card);
        }
      }
    }

    if (allSkills.length > 0) {
      const invCard = el("div", "glass-card");
      invCard.appendChild(el("h3", "card-title", t("evolveAllSkills")));
      const wrap = el("div", "table-wrap");
      const table = el("table", "data-table");
      const thead = el("thead");
      const hRow = el("tr");
      [t("evolveColSkill"), t("evolveColState"), t("evolveColOrigin"), t("evolveColRev"), t("evolveColScore"), t("evolveHashSha")].forEach(function (h) {
        hRow.appendChild(el("th", "", h));
      });
      thead.appendChild(hRow);
      table.appendChild(thead);

      const tbody = el("tbody");
      for (let i = 0; i < allSkills.length; i += 1) {
        const s = allSkills[i];
        const tr = el("tr");
        tr.appendChild(el("td", "mono-cell", safeStr(s.name)));
        const stTd = el("td");
        stTd.appendChild(el("span", "badge " + (s.state === "active" ? "badge-live" : (s.state === "needs_confirm" ? "badge-confirm" : "badge-neutral")), safeStr(s.state)));
        tr.appendChild(stTd);
        tr.appendChild(el("td", "", safeStr(s.origin)));
        tr.appendChild(el("td", "mono-cell", "r" + Number(s.revision || 1)));
        tr.appendChild(el("td", "mono-cell", (Number(s.decayed_score_milli || 0) / 1000).toFixed(2)));
        const shaTd = el("td");
        if (s.content_sha256) {
          shaTd.appendChild(makeHashPill(s.content_sha256, ""));
        }
        tr.appendChild(shaTd);
        tbody.appendChild(tr);
      }
      table.appendChild(tbody);
      wrap.appendChild(table);
      invCard.appendChild(wrap);
      dom.skillsContent.appendChild(invCard);
    }
  }

  function renderOntologyView(ev) {
    clearNode(dom.ontologyContent);
    dom.ontologyDriftBanner.hidden = true;

    if (!ev || ev.error) {
      dom.ontologyBotPill.hidden = true;
      dom.ontologyContent.appendChild(el("div", "empty-state", ev && ev.error ? safeStr(ev.error) : t("evolveEmpty")));
      return;
    }

    dom.ontologyBotPill.hidden = !ev.bot;
    dom.ontologyBotPill.textContent = ev.bot ? "@" + safeStr(ev.bot) : "";

    const onto = ev.ontology || {};
    const drift = onto.drift || {};
    const storage = onto.kg_storage || {};

    if (drift.drift_halted) {
      dom.ontologyDriftBanner.hidden = false;
      dom.ontologyDriftBanner.textContent = t("evolveDriftHalted") + " (" + Number(drift.drift_score || 0).toFixed(3) + ")";
    }

    const kpi = el("div", "kpi-grid");
    kpi.appendChild(makeStatCard(t("evolveTypes"), Number(drift.active_types || 0), "+" + Number(drift.candidate_types || 0) + " cand", ""));
    kpi.appendChild(makeStatCard(t("evolvePredicates"), Number(drift.active_predicates || 0), "", ""));
    kpi.appendChild(makeStatCard(t("evolveEntities"), Number(drift.entities || 0), "", "is-accent"));
    kpi.appendChild(makeStatCard(t("evolveEdges"), Number(drift.relations || 0), "", ""));
    const driftScore = Number(drift.drift_score || 0);
    const driftThresh = Number(drift.drift_threshold || 0.25);
    kpi.appendChild(makeStatCard(t("evolveDrift"), driftScore.toFixed(3), t("evolveDriftThreshold") + " " + driftThresh.toFixed(2), drift.drift_halted ? "is-danger" : (driftScore >= driftThresh * 0.7 ? "is-confirm" : "is-ok")));
    dom.ontologyContent.appendChild(kpi);

    const capCard = el("div", "glass-card");
    const capHead = el("div", "card-head");
    capHead.appendChild(el("h3", "card-title", t("evolveKgSize")));
    const pct = Math.max(0, Math.min(100, Number(storage.usage_percent || 0)));
    capHead.appendChild(el("span", "meta-pill", formatBytes(storage.total_bytes) + " / " + formatBytes(storage.max_bytes || 268435456) + " (" + pct.toFixed(2) + "%)"));
    capCard.appendChild(capHead);
    capCard.appendChild(makeMeter(pct, 100, pct >= 90 ? "is-danger" : (pct >= 80 ? "is-warn" : "is-ok"), t("evolveKgSize")));
    dom.ontologyContent.appendChild(capCard);

    const violations = Array.isArray(drift.violations) ? drift.violations : [];
    if (violations.length > 0) {
      const vCard = el("div", "glass-card is-deny");
      vCard.appendChild(el("h3", "card-title", t("evolveViolations") + " (" + violations.length + ")"));
      const vList = el("div", "audit-list");
      for (let i = 0; i < violations.length; i += 1) {
        const row = el("div", "audit-row is-deny");
        row.appendChild(el("div", "audit-row-reason", safeStr(violations[i].kind) + ": " + safeStr(violations[i].detail)));
        vList.appendChild(row);
      }
      vCard.appendChild(vList);
      dom.ontologyContent.appendChild(vCard);
    }

    const snapCard = el("div", "glass-card");
    snapCard.appendChild(el("h3", "card-title", t("evolveSnapshots")));
    const snaps = Array.isArray(drift.snapshots) ? drift.snapshots : [];
    if (snaps.length === 0) {
      snapCard.appendChild(el("div", "empty-state", t("evolveNoSnapshots")));
    } else {
      const list = el("div", "snapshot-timeline");
      const targetBot = safeStr(ev.bot || state.selectedBot);
      for (let i = 0; i < snaps.length; i += 1) {
        const s = snaps[i];
        const ver = Number(s.version);
        const rKey = "rollback:" + targetBot + ":" + ver;
        const confirming = state.pendingRollbackConfirmKey === rKey;

        const row = el("div", "snapshot-row");
        const top = el("div", "snapshot-row-top");
        const tGroup = el("div", "snapshot-title-group");
        tGroup.appendChild(el("span", "snapshot-version", "v" + ver));
        tGroup.appendChild(el("strong", "", safeStr(s.label)));
        tGroup.appendChild(el("span", "meta-pill", t("evolveDrift") + ": " + Number(s.drift_score || 0).toFixed(3)));
        if (s.type_count !== undefined && s.predicate_count !== undefined) {
          tGroup.appendChild(el("span", "meta-pill", Number(s.type_count) + "T / " + Number(s.predicate_count) + "P"));
        }
        if (s.conservative_verdict) {
          tGroup.appendChild(el("span", "badge badge-neutral", safeStr(s.conservative_verdict)));
        }
        top.appendChild(tGroup);

        const rbBtn = el("button", "btn btn-confirm btn-xs", t("evolveRollback"));
        rbBtn.type = "button";
        rbBtn.disabled = state.evolveBusy.has(rKey) || confirming;
        rbBtn.addEventListener("click", (function (k) {
          return function () {
            state.pendingRollbackConfirmKey = k;
            renderOntologyView(state.evolve);
          };
        })(rKey));
        top.appendChild(rbBtn);
        row.appendChild(top);

        if (s.schema_hash) {
          row.appendChild(makeHashPill(s.schema_hash, t("evolveHashSha")));
        }

        if (confirming) {
          const confirmBox = el("div", "rollback-confirm-box");
          confirmBox.appendChild(el("span", "", t("evolveRollbackPromptPrefix") + ver + t("evolveRollbackPromptSuffix")));
          const cActions = el("div", "rollback-confirm-actions");
          const doBtn = el("button", "btn btn-danger btn-xs", t("confirmAction"));
          doBtn.type = "button";
          doBtn.disabled = state.evolveBusy.has(rKey);
          doBtn.addEventListener("click", (function (bSlug, vNum, k) {
            return function () { submitOntologyRollback(bSlug, vNum, k); };
          })(targetBot, ver, rKey));
          const cancelBtn = el("button", "btn btn-ghost btn-xs", t("cancel"));
          cancelBtn.type = "button";
          cancelBtn.addEventListener("click", function () {
            state.pendingRollbackConfirmKey = null;
            renderOntologyView(state.evolve);
          });
          cActions.appendChild(doBtn);
          cActions.appendChild(cancelBtn);
          confirmBox.appendChild(cActions);
          row.appendChild(confirmBox);
        }
        list.appendChild(row);
      }
      snapCard.appendChild(list);
    }
    dom.ontologyContent.appendChild(snapCard);
  }

  function renderJevView(ev) {
    clearNode(dom.jevContent);
    if (!ev || ev.error) {
      dom.jevModeBadge.textContent = "off";
      dom.jevModeBadge.className = "badge badge-neutral";
      dom.jevContent.appendChild(el("div", "empty-state", ev && ev.error ? safeStr(ev.error) : t("evolveEmpty")));
      return;
    }

    const jev = ev.jev || {};
    const mode = safeStr(jev.mode || "off");
    dom.jevModeBadge.textContent = mode;
    dom.jevModeBadge.className = "badge " + (mode !== "off" ? "badge-live" : "badge-neutral");

    const rtk = jev.rtk || {};
    const p2 = jev.p2_eval || {};

    const heroes = el("div", "hero-grid");
    heroes.appendChild(makeStatCard(t("evolveMode"), mode.toUpperCase(), safeStr(jev.qev_gateway_url || ""), mode !== "off" ? "is-ok" : "", true));
    heroes.appendChild(makeStatCard(
      t("evolveRtkSaved"),
      formatBytes(rtk.total_omitted_bytes),
      "~" + Number(rtk.estimated_tokens_saved || 0).toLocaleString() + " " + t("evolveRtkTokens") + " · " + Number(rtk.savings_percent || 0) + "% (" + Number(rtk.total_runs || 0) + " " + t("evolveRtkRuns") + ")",
      "is-accent"
    ));
    heroes.appendChild(makeStatCard(
      t("evolveBulkhead"),
      jev.bulkhead_in_flight ? t("evolveBulkheadBusy") : t("evolveBulkheadIdle"),
      t("evolveBulkheadQueue") + ": " + Number(jev.bulkhead_high_waiters || 0) + " · " + t("evolveCache") + ": " + Number(jev.cache_entries || 0),
      "",
      true
    ));
    heroes.appendChild(makeStatCard(
      t("evolveP2Eval"),
      Number(p2.completed || 0) + " " + t("evolveP2Ok"),
      t("evolveP2Yield") + ": " + Number(p2.yielded_busy || 0) + " · " + t("evolveP2Def") + ": " + Number(p2.deferred || 0),
      "",
      true
    ));
    dom.jevContent.appendChild(heroes);

    // Wave 2: JEV Backend & Safety Policy Card
    const beCard = el("div", "glass-card");
    beCard.appendChild(el("h3", "card-title", t("w2JevBackendTitle")));
    const beForm = el("div", "w2-jev-form");

    const mkField = function (labelTxt, inputEl) {
      const f = el("div", "provider-field");
      f.appendChild(el("label", "compact-label", labelTxt));
      f.appendChild(inputEl);
      return f;
    };

    const beSel = el("select", "select-input");
    beSel.setAttribute("aria-label", t("w2JevBackendLabel"));
    const curBackend = safeStr(jev.backend || "offline_fallback");
    const backendConfigs = (jev.backend_configs && typeof jev.backend_configs === "object") ? jev.backend_configs : {};
    const cfgForKind = function (kind) {
      const saved = backendConfigs[kind];
      return {
        url: safeStr((saved && typeof saved.url === "string") ? saved.url : ""),
        model: safeStr((saved && typeof saved.model === "string") ? saved.model : ""),
        api_key_env: safeStr((saved && typeof saved.api_key_env === "string") ? saved.api_key_env : "")
      };
    };
    [
      "local_qev_gateway",
      "api",
      "local_direct_llama",
      "gemini_decision",
      "ollama",
      "lm_studio",
      "offline_fallback"
    ].forEach(function (kind) {
      const opt = el("option", "", kind);
      opt.value = kind;
      if (kind === curBackend) opt.selected = true;
      beSel.appendChild(opt);
    });
    beForm.appendChild(mkField(t("w2JevBackendLabel"), beSel));

    const modeSel = el("select", "select-input");
    modeSel.setAttribute("aria-label", t("w2JevModeLabel"));
    ["off", "shadow", "advisory", "enforce"].forEach(function (m) {
      const opt = el("option", "", m);
      opt.value = m;
      if (m === mode) opt.selected = true;
      modeSel.appendChild(opt);
    });
    beForm.appendChild(mkField(t("w2JevModeLabel"), modeSel));

    const revSel = el("select", "select-input");
    revSel.setAttribute("aria-label", t("w2JevReviewOnErrorLabel"));
    const curRev = safeStr(jev.review_on_error || "pass");
    [
      ["pass", t("w2JevReviewPass")],
      ["deny", t("w2JevReviewDeny")]
    ].forEach(function (pair) {
      const opt = el("option", "", pair[1]);
      opt.value = pair[0];
      if (pair[0] === curRev) opt.selected = true;
      revSel.appendChild(opt);
    });
    beForm.appendChild(mkField(t("w2JevReviewOnErrorLabel"), revSel));

    const initEp = cfgForKind(curBackend);
    const urlInp = el("input", "text-input");
    urlInp.type = "text";
    urlInp.autocomplete = "off";
    urlInp.spellcheck = false;
    urlInp.value = initEp.url;
    urlInp.setAttribute("aria-label", t("w2JevBackendUrlLabel"));
    beForm.appendChild(mkField(t("w2JevBackendUrlLabel"), urlInp));

    const beModelInp = el("input", "text-input");
    beModelInp.type = "text";
    beModelInp.autocomplete = "off";
    beModelInp.spellcheck = false;
    beModelInp.value = initEp.model;
    beModelInp.setAttribute("aria-label", t("w2JevBackendModelLabel"));
    beForm.appendChild(mkField(t("w2JevBackendModelLabel"), beModelInp));

    const beEnvInp = el("input", "text-input");
    beEnvInp.type = "text";
    beEnvInp.autocomplete = "off";
    beEnvInp.spellcheck = false;
    beEnvInp.value = initEp.api_key_env;
    beEnvInp.setAttribute("aria-label", t("w2JevApiKeyEnvLabel"));
    beForm.appendChild(mkField(t("w2JevApiKeyEnvLabel"), beEnvInp));

    const beEmbedInp = el("input", "text-input");
    beEmbedInp.type = "text";
    beEmbedInp.autocomplete = "off";
    beEmbedInp.spellcheck = false;
    beEmbedInp.value = safeStr(jev.bge_embed_url || "");
    beEmbedInp.setAttribute("aria-label", t("w2JevEmbedUrlLabel"));
    beForm.appendChild(mkField(t("w2JevEmbedUrlLabel"), beEmbedInp));

    const beRerankInp = el("input", "text-input");
    beRerankInp.type = "text";
    beRerankInp.autocomplete = "off";
    beRerankInp.spellcheck = false;
    beRerankInp.value = safeStr(jev.bge_reranker_url || "");
    beRerankInp.setAttribute("aria-label", t("w2JevRerankerUrlLabel"));
    beForm.appendChild(mkField(t("w2JevRerankerUrlLabel"), beRerankInp));

    // S-M8: Prefill each decision backend's own URL, model, and env var on selector change.
    beSel.addEventListener("change", function () {
      const ep = cfgForKind(beSel.value);
      urlInp.value = ep.url;
      beModelInp.value = ep.model;
      beEnvInp.value = ep.api_key_env;
    });

    beCard.appendChild(beForm);
    const beActions = el("div", "provider-actions-row");
    const beSaveBtn = el("button", "btn btn-primary btn-xs", t("w2JevSaveBackendBtn"));
    beSaveBtn.type = "button";
    beSaveBtn.addEventListener("click", function () {
      saveJevBackend({
        backend: beSel.value,
        mode: modeSel.value,
        review_on_error: revSel.value,
        url: urlInp.value.trim(),
        model: beModelInp.value.trim(),
        api_key_env: beEnvInp.value.trim(),
        embed_url: beEmbedInp.value.trim(),
        reranker_url: beRerankInp.value.trim()
      });
    });
    beActions.appendChild(beSaveBtn);
    beCard.appendChild(beActions);
    dom.jevContent.appendChild(beCard);

    // Wave 2: Operation Live Trace Cards (RouteSkills / PruneContext / Review)
    const opsCard = el("div", "glass-card");
    opsCard.appendChild(el("h3", "card-title", t("w2JevOpsTitle")));
    const opsGrid = el("div", "w2-ops-grid");
    const opReceipts = Array.isArray(jev.receipt_entries) ? jev.receipt_entries : [];
    const opDecisions = Array.isArray(jev.recent_decisions) ? jev.recent_decisions : [];
    [
      { label: t("w2JevOpRouteSkills"), keys: ["route_skills", "route-skills", "routeskills"] },
      { label: t("w2JevOpPruneContext"), keys: ["prune_context", "prune-context", "prunecontext"] },
      { label: t("w2JevOpReview"), keys: ["review"] }
    ].forEach(function (spec) {
      const box = el("div", "w1-card");
      const matchesOp = function (raw) {
        const s = safeStr(raw || "").toLowerCase();
        return spec.keys.some(function (k) { return s.indexOf(k) !== -1; });
      };
      const matchedRec = opReceipts.filter(function (r) {
        const d = r && r.detail ? r.detail : {};
        return matchesOp(r && r.action) || matchesOp(d.op) || matchesOp(d.operation);
      });
      const matchedDec = opDecisions.filter(function (d) {
        return matchesOp(d && d.op);
      });
      const head = el("div", "w1-card-head");
      head.appendChild(el("strong", "w1-panel-title", spec.label));
      head.appendChild(el("span", "badge badge-neutral", String(matchedRec.length + matchedDec.length)));
      box.appendChild(head);
      if (matchedRec.length === 0 && matchedDec.length === 0) {
        box.appendChild(el("div", "agent-orca-note", t("w2JevNoOpTraces")));
      } else {
        const latestRec = matchedRec[0];
        if (latestRec) {
          const det = latestRec.detail || {};
          const meta = el("div", "w2-pill-row");
          if (det.backend) meta.appendChild(el("span", "meta-pill", safeStr(det.backend)));
          if (det.verdict) meta.appendChild(el("span", "badge badge-neutral", safeStr(det.verdict)));
          box.appendChild(meta);
          if (det.receipt_sha256) {
            box.appendChild(makeHashPill(det.receipt_sha256, "v2"));
          }
        } else {
          const latestDec = matchedDec[matchedDec.length - 1];
          const meta = el("div", "w2-pill-row");
          if (latestDec.backend) meta.appendChild(el("span", "meta-pill", safeStr(latestDec.backend)));
          if (latestDec.verdict) meta.appendChild(el("span", "badge badge-neutral", safeStr(latestDec.verdict)));
          meta.appendChild(el("span", "mono-cell", Number(latestDec.latency_ms || 0) + "ms"));
          box.appendChild(meta);
          if (latestDec.receipt_sha256) {
            box.appendChild(makeHashPill(latestDec.receipt_sha256, "v2"));
          }
        }
      }
      opsGrid.appendChild(box);
    });
    opsCard.appendChild(opsGrid);
    dom.jevContent.appendChild(opsCard);

    // Non-wrapping Circuit Breakers Card
    const brCard = el("div", "glass-card");
    brCard.appendChild(el("h3", "card-title", t("evolveBreakers")));
    const breakers = Array.isArray(jev.breakers) ? jev.breakers : [];
    if (breakers.length === 0) {
      brCard.appendChild(el("div", "empty-state", t("evolveNoBreakers")));
    } else {
      const brRow = el("div", "breaker-row");
      for (let i = 0; i < breakers.length; i += 1) {
        const b = breakers[i];
        const st = safeStr(b.state || "closed").replace(/[^a-z_]/gi, "");
        const pill = el("div", "breaker-pill is-" + st);
        const dot = el("span", "breaker-dot");
        dot.setAttribute("aria-hidden", "true");
        pill.appendChild(dot);
        pill.appendChild(el("span", "", safeStr(b.backend) + ":"));
        pill.appendChild(el("span", "breaker-state", st));
        pill.appendChild(el("span", "breaker-fails", Number(b.consecutive_failures || 0) + " " + t("evolveBreakerErrs")));
        brRow.appendChild(pill);
      }
      brCard.appendChild(brRow);
    }
    dom.jevContent.appendChild(brCard);

    // Recent Routing Decisions Table
    const decCard = el("div", "glass-card");
    const decisions = Array.isArray(jev.recent_decisions) ? jev.recent_decisions : [];
    decCard.appendChild(el("h3", "card-title", t("evolveRecentDecisions") + " (" + decisions.length + ")"));
    if (decisions.length === 0) {
      decCard.appendChild(el("div", "empty-state", t("evolveNoDecisions")));
    } else {
      const wrap = el("div", "table-wrap");
      const table = el("table", "data-table");
      const thead = el("thead");
      const hRow = el("tr");
      [t("evolveColOp"), t("evolveColLane"), t("evolveColBackend"), t("evolveColVerdict"), t("evolveColLatency"), t("evolveColReceipt")].forEach(function (h) {
        hRow.appendChild(el("th", "", h));
      });
      thead.appendChild(hRow);
      table.appendChild(thead);

      const tbody = el("tbody");
      for (let i = 0; i < Math.min(decisions.length, 20); i += 1) {
        const d = decisions[i];
        const tr = el("tr");
        tr.appendChild(el("td", "mono-cell", safeStr(d.op || "jev")));
        const laneTd = el("td");
        laneTd.appendChild(el("span", "meta-pill", safeStr(d.lane || "P1")));
        tr.appendChild(laneTd);
        tr.appendChild(el("td", "mono-cell", safeStr(d.backend || "offline_fallback")));
        const vText = safeStr(d.verdict || "—");
        const vTd = el("td");
        const vBadgeCls = vText === "permit"
          ? "badge-live"
          : (vText === "needs_confirm" ? "badge-confirm" : (vText === "reject" ? "badge-danger" : "badge-neutral"));
        vTd.appendChild(el("span", "badge " + vBadgeCls, vText));
        tr.appendChild(vTd);
        tr.appendChild(el("td", "mono-cell", Number(d.latency_ms || 0) + "ms"));
        const rcTd = el("td");
        if (d.receipt_sha256) {
          rcTd.appendChild(makeHashPill(d.receipt_sha256, ""));
        }
        tr.appendChild(rcTd);
        tbody.appendChild(tr);
      }
      table.appendChild(tbody);
      wrap.appendChild(table);
      decCard.appendChild(wrap);
    }
    dom.jevContent.appendChild(decCard);

    // Receipt v2 Audit Entries
    const receipts = Array.isArray(jev.receipt_entries) ? jev.receipt_entries : [];
    const recCard = el("div", "glass-card");
    recCard.appendChild(el("h3", "card-title", t("evolveReceipts") + " (" + receipts.length + ")"));
    if (receipts.length === 0) {
      recCard.appendChild(el("div", "empty-state", t("evolveNoReceipts")));
    } else {
      const list = el("div", "audit-list");
      for (let i = 0; i < Math.min(receipts.length, 10); i += 1) {
        const r = receipts[i];
        const detail = r.detail || {};
        const row = el("div", "audit-row");
        const top = el("div", "audit-row-top");
        const left = el("div", "confirm-card-idline");
        left.appendChild(el("span", "mono-cell", safeStr(r.action)));
        if (detail.lane) left.appendChild(el("span", "meta-pill", safeStr(detail.lane)));
        if (detail.backend) left.appendChild(el("span", "meta-pill", safeStr(detail.backend)));
        if (detail.verdict) left.appendChild(el("span", "badge badge-neutral", safeStr(detail.verdict)));
        top.appendChild(left);
        top.appendChild(el("span", "task-time", formatTimestamp(r.created_at, false)));
        row.appendChild(top);
        if (detail.receipt_sha256) {
          row.appendChild(makeHashPill(detail.receipt_sha256, t("evolveHashReceipt")));
        }
        list.appendChild(row);
      }
      recCard.appendChild(list);
    }
    recCard.appendChild(el("div", "rattle-note", t("evolveRattleNote")));
    dom.jevContent.appendChild(recCard);
  }

  function renderCuaView(ev) {
    clearNode(dom.cuaContent);
    if (!ev || ev.error) {
      dom.cuaStatusBadge.textContent = t("evolveCuaDisabled");
      dom.cuaStatusBadge.className = "badge badge-neutral";
      dom.cuaContent.appendChild(el("div", "empty-state", ev && ev.error ? safeStr(ev.error) : t("evolveEmpty")));
      return;
    }

    const cua = ev.cua || {};
    const enabled = Boolean(cua.enabled);
    dom.cuaStatusBadge.textContent = enabled ? t("evolveCuaEnabledBadge") : t("evolveCuaDisabled");
    dom.cuaStatusBadge.className = "badge " + (enabled ? "badge-live" : "badge-confirm");

    const heroCard = el("div", "glass-card " + (enabled ? "is-hero-ok" : "is-hero-warn"));
    const hero = el("div", "cua-hero");
    const left = el("div", "cua-hero-left");
    const shieldBox = el("div", "cua-shield-box" + (enabled ? " is-enabled" : ""));
    shieldBox.appendChild(makeSvgIcon("shield", ""));
    left.appendChild(shieldBox);
    const copy = el("div");
    copy.appendChild(el("h3", "cua-hero-title", enabled ? t("evolveCuaEnabledHero") : t("evolveCuaDisabledHero")));
    copy.appendChild(el("p", "cua-hero-desc", enabled ? t("evolveCuaEnabledDesc") : t("evolveCuaDisabledDesc")));
    left.appendChild(copy);
    hero.appendChild(left);
    hero.appendChild(el("span", "meta-pill", t("evolveCuaLimits") + ": " + Number(cua.max_actions_per_min || 0) + "/min · steps " + Number(cua.max_steps || 0) + " · repeat " + Number(cua.max_repeats || 0)));
    heroCard.appendChild(hero);
    dom.cuaContent.appendChild(heroCard);

    const kpi = el("div", "kpi-grid");
    const covVal = (cua.receipt_coverage_pct === null || cua.receipt_coverage_pct === undefined)
      ? (Number(cua.receipt_count || 0) + "/" + Number(cua.evaluated_count || 0))
      : (Number(cua.receipt_coverage_pct) + "%");
    kpi.appendChild(makeStatCard(t("evolveCuaCoverage"), covVal, Number(cua.receipt_count || 0) + "/" + Number(cua.evaluated_count || 0), "is-accent"));
    kpi.appendChild(makeStatCard(t("evolveCuaAllowed"), Number(cua.allowed_count || 0), "", Number(cua.allowed_count || 0) > 0 ? "is-ok" : ""));
    kpi.appendChild(makeStatCard(t("evolveCuaDenied"), Number(cua.denied_count || 0), "", Number(cua.denied_count || 0) > 0 ? "is-danger" : ""));
    kpi.appendChild(makeStatCard(t("evolveCuaConfirm"), Number(cua.needs_confirm_count || 0), "", Number(cua.needs_confirm_count || 0) > 0 ? "is-confirm" : ""));
    dom.cuaContent.appendChild(kpi);

    if (cua.receipt_coverage_pct !== null && cua.receipt_coverage_pct !== undefined) {
      const covBarCard = el("div", "glass-card");
      const covHead = el("div", "card-head");
      covHead.appendChild(el("span", "card-title", t("evolveCuaCoverage")));
      covHead.appendChild(el("span", "meta-pill", Number(cua.receipt_coverage_pct) + "%"));
      covBarCard.appendChild(covHead);
      covBarCard.appendChild(makeMeter(Number(cua.receipt_coverage_pct), 100, Number(cua.receipt_coverage_pct) >= 100 ? "is-ok" : "is-warn", t("evolveCuaCoverage")));
      dom.cuaContent.appendChild(covBarCard);
    }

    const denials = Array.isArray(cua.recent_denials) ? cua.recent_denials : [];
    const denCard = el("div", "glass-card");
    denCard.appendChild(el("h3", "card-title", t("evolveDenials") + " (" + denials.length + ")"));
    if (denials.length === 0) {
      denCard.appendChild(el("div", "empty-state", t("evolveNoDenials")));
    } else {
      const list = el("div", "audit-list");
      for (let i = 0; i < Math.min(denials.length, 15); i += 1) {
        const d = denials[i];
        const row = el("div", "audit-row is-deny");
        const top = el("div", "audit-row-top");
        const tags = el("div", "confirm-card-idline");
        tags.appendChild(el("span", "mono-cell", safeStr(d.action || "action")));
        tags.appendChild(el("span", "meta-pill", safeStr(d.stage || "opt_in")));
        if (d.tier) tags.appendChild(el("span", "badge badge-danger", safeStr(d.tier)));
        top.appendChild(tags);
        top.appendChild(el("span", "task-time", formatTimestamp(d.created_at, false)));
        row.appendChild(top);
        row.appendChild(el("div", "audit-row-reason", safeStr(d.reason || "")));
        if (d.receipt_sha256) {
          row.appendChild(makeHashPill(d.receipt_sha256, t("evolveHashReceipt")));
        }
        list.appendChild(row);
      }
      denCard.appendChild(list);
    }
    dom.cuaContent.appendChild(denCard);
  }

  function syncComposerRoleUi() {
    const isCoding = state.composerRole === "coding";
    dom.roleChatBtn.classList.toggle("is-active", !isCoding);
    dom.roleChatBtn.setAttribute("aria-pressed", isCoding ? "false" : "true");
    dom.roleCodingBtn.classList.toggle("is-active", isCoding);
    dom.roleCodingBtn.setAttribute("aria-pressed", isCoding ? "true" : "false");
    dom.codingWorkspaceBar.hidden = !isCoding;
    dom.promptInput.setAttribute("placeholder", isCoding ? t("codingComposerPlaceholder") : t("composerPlaceholder"));
    if (state.composerBusy) {
      dom.sendBtn.textContent = isCoding ? t("codingRunning") : t("sending");
    } else {
      dom.sendBtn.textContent = isCoding ? t("codingSend") : t("send");
    }
    if (isCoding) {
      syncCodingWorkspaceDefault();
    }
    renderCodingPlanCard();
  }

  function syncCodingWorkspaceDefault() {
    const bot = getSelectedBotObj();
    if (!bot) return;
    const defaultWs = safeStr(bot.coding_workspace || bot.workspace || "").trim();
    const curVal = dom.codingWorkspaceInput.value.trim();
    const prevDefault = safeStr(dom.codingWorkspaceInput.dataset.defaultWs || "").trim();
    if (!curVal || curVal === prevDefault) {
      dom.codingWorkspaceInput.value = defaultWs;
    }
    dom.codingWorkspaceInput.dataset.defaultWs = defaultWs;
  }

  function renderCodingPlanCard() {
    clearNode(dom.codingPlanCard);
    if (!state.lastCodingPlan || state.composerRole !== "coding") {
      dom.codingPlanCard.hidden = true;
      return;
    }
    const info = state.lastCodingPlan;
    const plan = info.plan || {};
    dom.codingPlanCard.hidden = false;

    const head = el("div", "card-head");
    const left = el("div", "confirm-card-idline");
    left.appendChild(el("span", "badge badge-dry", "dry-run"));
    left.appendChild(el("span", "card-title", t("codingPlanTitle")));
    head.appendChild(left);
    const closeBtn = el("button", "btn btn-ghost btn-xs", t("codingPlanClose"));
    closeBtn.type = "button";
    closeBtn.addEventListener("click", function () {
      state.lastCodingPlan = null;
      renderCodingPlanCard();
    });
    head.appendChild(closeBtn);
    dom.codingPlanCard.appendChild(head);

    const grid = el("div", "coding-plan-grid");
    addKv(grid, t("codingPlanRoute"), safeStr(plan.provider) + " / " + safeStr(plan.model));
    addKv(grid, t("codingPlanWorkspace"), safeStr(plan.workspace));
    addKv(grid, t("codingPlanThinking"), safeStr(plan.thinking));
    dom.codingPlanCard.appendChild(grid);

    if (Array.isArray(plan.command_preview) && plan.command_preview.length > 0) {
      dom.codingPlanCard.appendChild(el("div", "hash-label", t("codingPlanCmd")));
      dom.codingPlanCard.appendChild(el("pre", "code-block", plan.command_preview.join(" ")));
    }
    if (info.receipt_sha256) {
      dom.codingPlanCard.appendChild(makeHashPill(info.receipt_sha256, t("codingPlanReceipt")));
    }
  }

  function copyCliCommand(cmd) {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      navigator.clipboard.writeText(cmd).then(
        function () { showToast(t("agentsCopied"), "success"); },
        function () { showToast(t("agentsCopyFallback") + cmd, "warn"); }
      );
    } else {
      showToast(t("agentsCopyFallback") + cmd, "warn");
    }
  }

  function saveProviderDraft(provId, patch) {
    if (!provId || !patch || typeof patch !== "object") return;
    const key = String(provId);
    const prev = state.providerDrafts[key] || {};
    const next = {
      model: Object.prototype.hasOwnProperty.call(patch, "model") ? String(patch.model) : prev.model,
      auth_source: Object.prototype.hasOwnProperty.call(patch, "auth_source") ? String(patch.auth_source) : prev.auth_source,
      api_key_env: Object.prototype.hasOwnProperty.call(patch, "api_key_env") ? String(patch.api_key_env) : prev.api_key_env,
      base_url: Object.prototype.hasOwnProperty.call(patch, "base_url") ? String(patch.base_url) : prev.base_url
    };
    state.providerDrafts[key] = next;
  }

  function clearProviderDraft(provId) {
    if (!provId) return;
    delete state.providerDrafts[String(provId)];
  }

  function updateProviderBusyButtons() {
    if (!dom.agentsRouterSection) return;
    const cards = dom.agentsRouterSection.querySelectorAll(".provider-api-card");
    for (let i = 0; i < cards.length; i += 1) {
      const card = cards[i];
      const isAvail = card.getAttribute("data-provider-available") === "1";
      const hasBot = Boolean(getSelectedBotObj());
      const saveBtn = card.querySelector("[data-provider-action='save']");
      if (saveBtn) {
        saveBtn.disabled = state.providersBusy;
        saveBtn.textContent = state.providersBusy ? t("providersSaving") : t("providersSaveBtn");
      }
      const useBotBtn = card.querySelector("[data-provider-action='use-bot']");
      if (useBotBtn) {
        useBotBtn.disabled = state.providersBusy || !isAvail || !hasBot;
      }
      const primaryBtn = card.querySelector("[data-provider-action='primary']");
      if (primaryBtn) {
        primaryBtn.disabled = state.providersBusy || !isAvail;
      }
      const rmBtn = card.querySelector("[data-provider-action='remove']");
      if (rmBtn) {
        rmBtn.disabled = state.providersBusy;
        rmBtn.textContent = state.providersBusy ? t("providersRemoving") : t("providersRemoveBtn");
      }
    }
  }

  function renderAgentsSection(opts) {
    const forceAll = Boolean(opts && opts.forceAll);
    const forceCard = opts && opts.forceCard ? String(opts.forceCard) : "";
    const snap = state.agents;

    let headerSlot = dom.agentsRouterSection.querySelector(".providers-header-slot");
    let apiSlot = dom.agentsRouterSection.querySelector(".providers-api-slot");
    let oauthSlot = dom.agentsRouterSection.querySelector(".providers-oauth-slot");
    if (forceAll || !headerSlot || !apiSlot || !oauthSlot) {
      clearNode(dom.agentsRouterSection);
      headerSlot = el("div", "providers-header-slot");
      apiSlot = el("div", "providers-api-slot");
      oauthSlot = el("div", "providers-oauth-slot");
      dom.agentsRouterSection.appendChild(headerSlot);
      dom.agentsRouterSection.appendChild(apiSlot);
      dom.agentsRouterSection.appendChild(oauthSlot);
    }

    clearNode(headerSlot);
    clearNode(oauthSlot);

    const headerCard = el("div", "glass-card");
    const head = el("div", "card-head");
    const titleWrap = el("div", "agents-head-copy");
    titleWrap.appendChild(el("h3", "card-title", t("agentsSectionTitle")));
    titleWrap.appendChild(el("p", "view-subtitle", t("agentsSectionSubtitle")));
    head.appendChild(titleWrap);

    const actions = el("div", "agents-head-actions");
    if (snap) {
      actions.appendChild(el("span", "badge " + (snap.orca_available ? "badge-live" : "badge-neutral"), snap.orca_available ? t("agentsOrcaReady") : t("agentsOrcaOffline")));
    }
    const refreshBtn = el("button", "btn btn-ghost btn-sm", state.agentsBusy ? t("agentsRefreshing") : t("agentsRefreshBtn"));
    refreshBtn.type = "button";
    refreshBtn.disabled = state.agentsBusy;
    refreshBtn.addEventListener("click", refreshAgents);
    actions.appendChild(refreshBtn);

    const syncBtn = el("button", "btn btn-primary btn-sm", state.agentsBusy ? t("agentsSyncing") : t("agentsSyncBtn"));
    syncBtn.type = "button";
    syncBtn.disabled = state.agentsBusy;
    syncBtn.addEventListener("click", syncAgentsRouter);
    actions.appendChild(syncBtn);
    head.appendChild(actions);
    headerCard.appendChild(head);

    if (!snap) {
      headerCard.appendChild(el("div", "empty-state", t("agentsLoading")));
      headerSlot.appendChild(headerCard);
      clearNode(apiSlot);
      return;
    }

    const agentsList = Array.isArray(snap.agents) ? snap.agents : [];
    const loggedInCount = Array.isArray(snap.logged_in_agents) ? snap.logged_in_agents.length : 0;
    const apiList = Array.isArray(state.apiProviders) ? state.apiProviders : [];
    const readyApiCount = apiList.filter(function (p) { return p && p.available; }).length;
    const summaryRow = el("div", "agents-summary-row");
    summaryRow.appendChild(el("span", "meta-pill is-bot", loggedInCount + " / " + agentsList.length + " " + t("providersSummaryOauth")));
    summaryRow.appendChild(el("span", "meta-pill", readyApiCount + " / " + apiList.length + " " + t("providersSummaryApi")));
    summaryRow.appendChild(el("span", "meta-pill", Number(snap.total_available_models || 0) + " " + t("agentsSummaryAvailable")));
    if (Array.isArray(snap.ready_router_profiles) && snap.ready_router_profiles.length > 0) {
      summaryRow.appendChild(el("span", "meta-pill", t("agentsReadyProfiles") + ": " + snap.ready_router_profiles.join(", ")));
    }
    headerCard.appendChild(summaryRow);
    headerSlot.appendChild(headerCard);

    if (state.providersVaultError) {
      clearNode(apiSlot);
      const apiSubErr = el("div", "providers-subhead");
      apiSubErr.appendChild(el("h4", "providers-subhead-title", t("providersApiSubhead")));
      apiSubErr.appendChild(el("span", "badge badge-danger", t("providersVaultErrorBadge")));
      apiSlot.appendChild(apiSubErr);
      const banner = el("div", "alert-banner is-danger providers-vault-error");
      banner.setAttribute("role", "alert");
      banner.appendChild(el("strong", "", t("providersVaultErrorTitle")));
      banner.appendChild(el("div", "providers-vault-error-msg", safeStr(state.providersVaultError)));
      banner.appendChild(el("div", "providers-vault-error-hint", t("providersVaultErrorHint")));
      apiSlot.appendChild(banner);
    } else if (apiList.length > 0) {
      let apiSub = apiSlot.querySelector(".providers-subhead");
      let apiGrid = apiSlot.querySelector(".providers-api-grid");
      if (!apiSub || !apiGrid) {
        clearNode(apiSlot);
        apiSub = el("div", "providers-subhead");
        apiGrid = el("div", "providers-api-grid");
        apiSlot.appendChild(apiSub);
        apiSlot.appendChild(apiGrid);
      }
      clearNode(apiSub);
      apiSub.appendChild(el("h4", "providers-subhead-title", t("providersApiSubhead")));
      apiSub.appendChild(el("span", "badge badge-neutral", readyApiCount + " / " + apiList.length));
      patchApiProvidersGrid(apiGrid, apiList, forceAll, forceCard);
    } else {
      clearNode(apiSlot);
    }

    const oauthSub = el("div", "providers-subhead");
    oauthSub.appendChild(el("h4", "providers-subhead-title", t("providersOauthSubhead")));
    oauthSub.appendChild(el("span", "badge badge-neutral", loggedInCount + " / " + agentsList.length));
    oauthSlot.appendChild(oauthSub);

    if (agentsList.length === 0) {
      oauthSlot.appendChild(el("div", "empty-state", t("agentsEmpty")));
      return;
    }

    const grid = el("div", "agents-grid");
    for (let i = 0; i < agentsList.length; i += 1) {
      const ag = agentsList[i];
      const card = el("div", "glass-card agent-card" + (ag.logged_in ? " is-online" : ""));

      const cHead = el("div", "agent-card-head");
      const nameWrap = el("div", "agent-title-wrap");
      nameWrap.appendChild(el("span", "badge " + (ag.is_acp ? "badge-bot" : "badge-neutral"), ag.is_acp ? t("w2AcpBadge") : t("providersOauthBadge")));
      nameWrap.appendChild(el("strong", "agent-name", safeStr(ag.display_name || ag.agent)));
      nameWrap.appendChild(el("span", "mono-cell agent-slug", safeStr(ag.agent)));
      if (ag.auto_switch_eligible) {
        nameWrap.appendChild(el("span", "badge badge-neutral", t("w2AutoSwitchBadge")));
      }
      cHead.appendChild(nameWrap);

      let badgeCls = "badge-neutral";
      let badgeTxt = t("agentsNotInstalled");
      if (ag.logged_in) {
        badgeCls = "badge-live";
        badgeTxt = t("agentsLoggedIn");
      } else if (ag.installed) {
        badgeCls = "badge-confirm";
        badgeTxt = t("agentsSignedOut");
      }
      cHead.appendChild(el("span", "badge " + badgeCls, badgeTxt));
      card.appendChild(cHead);

      const meta = el("div", "agent-meta-row");
      if (ag.auth_source) {
        meta.appendChild(el("span", "meta-pill", safeStr(ag.auth_source)));
      }
      if (ag.account_label) {
        meta.appendChild(el("span", "meta-pill is-bot", safeStr(ag.account_label)));
      }
      if (ag.version) {
        meta.appendChild(el("span", "meta-pill", truncate(ag.version, 22)));
      }
      const models = Array.isArray(ag.models) ? ag.models : [];
      const availModels = models.filter(function (m) { return m && m.available; });
      const lockedCount = models.length - availModels.length;
      const discCount = availModels.filter(function (m) { return m.source === "discovered"; }).length;
      const catCount = availModels.length - discCount;
      meta.appendChild(el(
        "span",
        "meta-pill",
        availModels.length + " " + t("agentsModelsCount") +
          (availModels.length > 0 ? " (" + discCount + " " + t("agentsDiscoveredTag") + " / " + catCount + " " + t("agentsCatalogTag") + ")" : "") +
          (lockedCount > 0 ? " · " + lockedCount + " " + t("agentsLockedCount") : "")
      ));
      card.appendChild(meta);

      if (ag.capabilities && typeof ag.capabilities === "object") {
        const caps = ag.capabilities;
        const capRow = el("div", "w2-pill-row");
        capRow.appendChild(el("span", "compact-label", t("w2CapsLabel") + ":"));
        if (caps.protocol) {
          capRow.appendChild(el("span", "w2-cap-pill", safeStr(caps.protocol)));
        }
        if (caps.fork && caps.fork !== "unsupported") {
          capRow.appendChild(el("span", "w2-cap-pill is-on", t("w2CapFork") + ":" + safeStr(caps.fork)));
        }
        if (caps.rewind) capRow.appendChild(el("span", "w2-cap-pill is-on", t("w2CapRewind")));
        if (caps.compact) capRow.appendChild(el("span", "w2-cap-pill is-on", t("w2CapCompact")));
        if (caps.resume) capRow.appendChild(el("span", "w2-cap-pill is-on", t("w2CapResume")));
        if (caps.steering && caps.steering !== "none" && caps.steering !== "unsupported") {
          capRow.appendChild(el("span", "w2-cap-pill is-on", t("w2CapSteering") + ":" + safeStr(caps.steering)));
        }
        card.appendChild(capRow);
      }

      if (ag.logged_in && availModels.length > 0) {
        const modelRow = el("div", "agent-select-row");
        const modelSel = el("select", "select-input agent-select");
        modelSel.setAttribute("aria-label", ag.agent + " " + t("agentsDefaultModelLabel"));
        for (let m = 0; m < availModels.length; m += 1) {
          const item = availModels[m];
          const srcTag = item.source === "discovered" ? t("agentsDiscoveredTag") : t("agentsCatalogTag");
          const opt = el("option", "", item.id + " [" + srcTag + "]");
          opt.value = item.id;
          if (item.id === ag.default_model || item.is_default) {
            opt.selected = true;
          }
          modelSel.appendChild(opt);
        }
        modelRow.appendChild(modelSel);

        const setBtn = el("button", "btn btn-ghost btn-xs", t("agentsSetDefault"));
        setBtn.type = "button";
        setBtn.disabled = state.agentsBusy;
        setBtn.addEventListener("click", (function (agentId, selEl) {
          return function () {
            selectAgentOption({ agent: agentId, model: selEl.value, role: "both" });
          };
        })(ag.agent, modelSel));
        modelRow.appendChild(setBtn);

        const useBtn = el("button", "btn btn-primary btn-xs", t("agentsUseNow"));
        useBtn.type = "button";
        useBtn.disabled = !getSelectedBotObj();
        useBtn.addEventListener("click", (function (agentId, selEl) {
          return function () {
            updateBotConfig({ mode: "agent:" + agentId + "/" + selEl.value });
          };
        })(ag.agent, modelSel));
        modelRow.appendChild(useBtn);
        card.appendChild(modelRow);
      } else if (ag.logged_in) {
        card.appendChild(el("div", "agent-orca-note", t("agentsNoModelsReady")));
      }

      const managedAccounts = Array.isArray(ag.managed_accounts) ? ag.managed_accounts : [];
      if (managedAccounts.length > 0) {
        const mgWrap = el("div", "agent-managed-box");
        const mgHead = el("div", "agent-box-head");
        mgHead.appendChild(el("span", "compact-label", t("agentsManagedAccountLabel")));
        mgHead.appendChild(el("span", "badge badge-live", t("agentsDirectCliBadge")));
        mgWrap.appendChild(mgHead);

        const mgRow = el("div", "agent-select-row");
        const mgSel = el("select", "select-input agent-select");
        mgSel.setAttribute("aria-label", ag.agent + " " + t("agentsManagedAccountLabel"));
        for (let mIdx = 0; mIdx < managedAccounts.length; mIdx += 1) {
          const ma = managedAccounts[mIdx];
          const baseLbl = ma.is_system ? t("agentsSystemDefault") : safeStr(ma.label || ma.id);
          const provTag = ma.jeo_provider ? " [" + safeStr(ma.jeo_provider) + "]" : "";
          const countTag = ma.logged_in ? " (" + Number(ma.model_count || 0) + ")" : "";
          const opt = el("option", "", baseLbl + provTag + countTag);
          opt.value = safeStr(ma.id);
          if (ma.active || ma.id === ag.active_managed_account) {
            opt.selected = true;
          }
          mgSel.appendChild(opt);
        }
        mgRow.appendChild(mgSel);
        const switchBtn = el("button", "btn btn-primary btn-xs", state.agentsBusy ? t("agentsSwitchingAccount") : t("agentsSwitchAccountBtn"));
        switchBtn.type = "button";
        switchBtn.disabled = state.agentsBusy;
        switchBtn.addEventListener("click", (function (agentId, selEl) {
          return function () {
            switchManagedAccount(agentId, selEl.value);
          };
        })(ag.agent, mgSel));
        mgRow.appendChild(switchBtn);
        mgWrap.appendChild(mgRow);
        for (let cIdx = 0; cIdx < managedAccounts.length; cIdx += 1) {
          const ma = managedAccounts[cIdx];
          if (!ma || !ma.in_cooldown) continue;
          const cdRow = el("div", "w2-cooldown-row");
          cdRow.appendChild(el("span", "badge badge-confirm", t("w2CooldownBadge")));
          cdRow.appendChild(el("span", "mono-cell", safeStr(ma.label || ma.id)));
          if (ma.last_error_kind) {
            cdRow.appendChild(el("span", "meta-pill", safeStr(ma.last_error_kind)));
          }
          if (ma.cooldown_until) {
            cdRow.appendChild(el("span", "task-time", safeStr(ma.cooldown_until)));
          }
          const clrBtn = el("button", "btn btn-ghost btn-xs", t("w2ClearCooldownBtn"));
          clrBtn.type = "button";
          clrBtn.disabled = state.agentsBusy;
          clrBtn.addEventListener("click", (function (agentId, acctId) {
            return function () {
              clearAccountCooldown(agentId, acctId);
            };
          })(ag.agent, safeStr(ma.id)));
          cdRow.appendChild(clrBtn);
          mgWrap.appendChild(cdRow);
        }
        mgWrap.appendChild(el("div", "agent-orca-note", t("agentsManagedNote")));
        card.appendChild(mgWrap);
      }

      const orcaAccounts = Array.isArray(ag.orca_accounts) ? ag.orca_accounts : [];
      if (snap.orca_available && orcaAccounts.length > 0) {
        const orcaWrap = el("div", "agent-orca-box");
        const orcaHead = el("div", "agent-box-head");
        orcaHead.appendChild(el("span", "compact-label", t("agentsOrcaAccountLabel")));
        orcaHead.appendChild(el("span", "badge badge-neutral", t("agentsOrcaHostBadge")));
        orcaWrap.appendChild(orcaHead);
        const orcaRow = el("div", "agent-select-row");
        const acctSel = el("select", "select-input agent-select");
        acctSel.setAttribute("aria-label", ag.agent + " " + t("agentsOrcaAccountLabel"));
        for (let a = 0; a < orcaAccounts.length; a += 1) {
          const acct = orcaAccounts[a];
          const opt = el("option", "", safeStr(acct.masked_label || acct.id));
          opt.value = safeStr(acct.selector || acct.id);
          if (acct.active || acct.selected) {
            opt.selected = true;
          }
          acctSel.appendChild(opt);
        }
        orcaRow.appendChild(acctSel);
        const applyBtn = el("button", "btn btn-ghost btn-xs", t("agentsApplyOrca"));
        applyBtn.type = "button";
        applyBtn.disabled = state.agentsBusy;
        applyBtn.addEventListener("click", (function (agentId, selEl) {
          return function () {
            selectAgentOption({ agent: agentId, account: selEl.value });
          };
        })(ag.agent, acctSel));
        orcaRow.appendChild(applyBtn);
        orcaWrap.appendChild(orcaRow);
        orcaWrap.appendChild(el("div", "agent-orca-note", t("agentsOrcaNote")));
        card.appendChild(orcaWrap);
      }

      const addHint = safeStr(ag.account_add_hint || "");
      if (addHint || (!ag.logged_in && ag.login_hint)) {
        const cmdBox = el("div", "agent-cmd-box");
        if (addHint) {
          cmdBox.appendChild(el("span", "compact-label", t("agentsAddAccountHintLabel")));
          const addRow = el("div", "agent-cmd-row");
          addRow.appendChild(el("code", "agent-cmd-code", addHint));
          const addCopy = el("button", "btn btn-ghost btn-xs", t("agentsCopyBtn"));
          addCopy.type = "button";
          addCopy.addEventListener("click", (function (cmd) {
            return function () { copyCliCommand(cmd); };
          })(addHint));
          addRow.appendChild(addCopy);
          cmdBox.appendChild(addRow);
        }
        if (!ag.logged_in && ag.login_hint) {
          cmdBox.appendChild(el("span", "compact-label", t("agentsLoginCmdLabel")));
          const cmdRow = el("div", "agent-cmd-row");
          cmdRow.appendChild(el("code", "agent-cmd-code", safeStr(ag.login_hint)));
          const copyBtn = el("button", "btn btn-ghost btn-xs", t("agentsCopyBtn"));
          copyBtn.type = "button";
          copyBtn.addEventListener("click", (function (cmd) {
            return function () { copyCliCommand(cmd); };
          })(safeStr(ag.login_hint)));
          cmdRow.appendChild(copyBtn);
          cmdBox.appendChild(cmdRow);
        }
        if (ag.orca_add_hint) {
          cmdBox.appendChild(el("span", "compact-label", t("agentsOrcaAddLabel")));
          const oRow = el("div", "agent-cmd-row");
          oRow.appendChild(el("code", "agent-cmd-code", safeStr(ag.orca_add_hint)));
          const oCopy = el("button", "btn btn-ghost btn-xs", t("agentsCopyBtn"));
          oCopy.type = "button";
          oCopy.addEventListener("click", (function (cmd) {
            return function () { copyCliCommand(cmd); };
          })(safeStr(ag.orca_add_hint)));
          oRow.appendChild(oCopy);
          cmdBox.appendChild(oRow);
        }
        card.appendChild(cmdBox);
      }

      grid.appendChild(card);
    }
    oauthSlot.appendChild(grid);
  }

  function buildApiProviderCard(ap) {
    const provKey = safeStr(ap.provider);
    const isOllamaOnly = provKey === "ollama";
    const isLocalBadge = ap.kind === "local";
    const supportsLocalOpt = provKey === "lmstudio" || provKey === "llama-cpp" || provKey === "vllm" || provKey === "openai-compat";
    const draft = state.providerDrafts[provKey] || {};
    const effectiveModel = typeof draft.model === "string" ? draft.model : safeStr(ap.default_model);
    const effectiveBase = typeof draft.base_url === "string" ? draft.base_url : safeStr(ap.base_url || "");
    const effectiveEnv = typeof draft.api_key_env === "string" ? draft.api_key_env : safeStr(ap.api_key_env || "");
    const effectiveAllowLocal = typeof draft.allow_local === "boolean" ? draft.allow_local : Boolean(ap.allow_local);
    const effectiveAuth = typeof draft.auth_source === "string"
      ? draft.auth_source
      : (supportsLocalOpt && (ap.auth_source === "local" || (ap.auth_source === "none" && isLocalBadge))
        ? "local"
        : ((ap.auth_source === "stored_key" || !ap.env_key_present) ? "stored_key" : "env_var"));

    const card = el("div", "glass-card provider-api-card" + (ap.available ? " is-online" : ""));
    card.setAttribute("data-provider-card", provKey);
    card.setAttribute("data-provider-available", ap.available ? "1" : "0");

    const cHead = el("div", "agent-card-head");
    const nameWrap = el("div", "agent-title-wrap");
    nameWrap.appendChild(el("span", "badge " + (isLocalBadge ? "badge-neutral" : "badge-bot"), isLocalBadge ? t("providersLocalBadge") : t("providersApiBadge")));
    nameWrap.appendChild(el("strong", "agent-name", safeStr(ap.display_name || ap.provider)));
    nameWrap.appendChild(el("span", "mono-cell agent-slug", provKey));
    if (ap.has_stored_key && ap.key_origin_bound) {
      nameWrap.appendChild(el("span", "badge badge-live", t("w2OriginBoundBadge")));
    }
    cHead.appendChild(nameWrap);

    let statusCls = "badge-neutral";
    let statusTxt = t("providersNotConfigured");
    if (ap.has_stored_key) {
      statusCls = "badge-live";
      statusTxt = t("providersStoredKeyBadge");
    } else if (ap.available && !isLocalBadge) {
      statusCls = "badge-live";
      statusTxt = t("providersEnvReadyBadge");
    } else if (ap.available) {
      statusCls = "badge-live";
      statusTxt = t("providersConfigured");
    } else if (ap.configured) {
      statusCls = "badge-confirm";
      statusTxt = t("providersConfigured");
    }
    cHead.appendChild(el("span", "badge " + statusCls, statusTxt));
    card.appendChild(cHead);

    const form = el("div", "provider-form-grid");

    // Model select + custom input
    const modelField = el("div", "provider-field");
    modelField.appendChild(el("label", "compact-label", t("providersModelLabel")));
    const modelSel = el("select", "select-input");
    modelSel.setAttribute("aria-label", provKey + " model preset");
    const curated = Array.isArray(ap.models) && ap.models.length > 0 ? ap.models : [ap.default_model];
    for (let m = 0; m < curated.length; m += 1) {
      const opt = el("option", "", safeStr(curated[m]));
      opt.value = safeStr(curated[m]);
      if (safeStr(curated[m]) === effectiveModel) {
        opt.selected = true;
      }
      modelSel.appendChild(opt);
    }
    const modelInput = el("input", "text-input");
    modelInput.type = "text";
    modelInput.autocomplete = "off";
    modelInput.spellcheck = false;
    modelInput.value = effectiveModel;
    modelInput.placeholder = t("providersModelCustomPlaceholder");
    modelInput.setAttribute("aria-label", provKey + " custom model id");
    modelSel.addEventListener("change", (function (pId, inp) {
      return function () {
        inp.value = this.value;
        saveProviderDraft(pId, { model: this.value });
      };
    })(provKey, modelInput));
    modelInput.addEventListener("input", (function (pId) {
      return function () {
        saveProviderDraft(pId, { model: this.value });
      };
    })(provKey));
    modelField.appendChild(modelSel);
    modelField.appendChild(modelInput);
    form.appendChild(modelField);

    let authSel = null;
    let keyInput = null;
    let envInput = null;
    let localChk = null;

    if (!isOllamaOnly) {
      const authField = el("div", "provider-field");
      authField.appendChild(el("label", "compact-label", t("providersAuthSourceLabel")));
      authSel = el("select", "select-input");
      authSel.setAttribute("aria-label", provKey + " auth source");
      const optStored = el("option", "", t("providersAuthStoredKey"));
      optStored.value = "stored_key";
      const optEnv = el("option", "", t("providersAuthEnvVar"));
      optEnv.value = "env_var";
      authSel.appendChild(optStored);
      authSel.appendChild(optEnv);
      if (supportsLocalOpt) {
        const optLocal = el("option", "", t("providersAuthLocal"));
        optLocal.value = "local";
        authSel.appendChild(optLocal);
      }
      authSel.value = effectiveAuth;
      authField.appendChild(authSel);
      form.appendChild(authField);

      const keyField = el("div", "provider-field");
      keyField.appendChild(el("label", "compact-label", t("providersApiKeyLabel")));
      keyInput = el("input", "text-input");
      keyInput.type = "password";
      keyInput.autocomplete = "new-password";
      keyInput.spellcheck = false;
      keyInput.placeholder = ap.has_stored_key ? t("providersApiKeyReplacePlaceholder") : t("providersApiKeyPlaceholder");
      keyInput.setAttribute("aria-label", provKey + " api key");
      keyField.appendChild(keyInput);
      form.appendChild(keyField);

      const envField = el("div", "provider-field");
      envField.appendChild(el("label", "compact-label", t("providersEnvVarLabel")));
      envInput = el("input", "text-input");
      envInput.type = "text";
      envInput.autocomplete = "off";
      envInput.spellcheck = false;
      envInput.value = effectiveEnv;
      envInput.setAttribute("aria-label", provKey + " env var name");
      envInput.addEventListener("input", (function (pId) {
        return function () {
          saveProviderDraft(pId, { api_key_env: this.value });
        };
      })(provKey));
      envField.appendChild(envInput);
      form.appendChild(envField);

      const syncAuthVisibility = function () {
        const val = authSel.value;
        keyField.hidden = val !== "stored_key";
        envField.hidden = val !== "env_var";
      };
      authSel.addEventListener("change", (function (pId) {
        return function () {
          saveProviderDraft(pId, { auth_source: this.value });
          syncAuthVisibility();
        };
      })(provKey));
      syncAuthVisibility();
    } else {
      form.appendChild(el("div", "agent-orca-note", t("providersAuthLocal")));
    }

    // S-M13: Keep allow_local checkbox visible and reversible even after saving openai-compat/vllm/llama-cpp.
    if (supportsLocalOpt) {
      const localWrap = el("label", "w2-checkbox-row");
      localChk = el("input", "");
      localChk.type = "checkbox";
      localChk.checked = effectiveAllowLocal;
      localChk.setAttribute("aria-label", provKey + " allow local");
      localChk.addEventListener("change", (function (pId) {
        return function () {
          saveProviderDraft(pId, { allow_local: this.checked });
        };
      })(provKey));
      localWrap.appendChild(localChk);
      localWrap.appendChild(el("span", "compact-label", t("w2AllowLocalLabel")));
      form.appendChild(localWrap);
      form.appendChild(el("div", "agent-orca-note", t("w2AllowLocalHint")));
    }

    const baseField = el("div", "provider-field");
    baseField.appendChild(el("label", "compact-label", t("providersBaseUrlLabel")));
    const baseInput = el("input", "text-input");
    baseInput.type = "text";
    baseInput.autocomplete = "off";
    baseInput.spellcheck = false;
    baseInput.value = effectiveBase;
    baseInput.placeholder = safeStr(ap.default_base_url || "");
    baseInput.setAttribute("aria-label", provKey + " base url");
    baseInput.addEventListener("input", (function (pId) {
      return function () {
        saveProviderDraft(pId, { base_url: this.value });
      };
    })(provKey));
    baseField.appendChild(baseInput);
    form.appendChild(baseField);

    card.appendChild(form);

    const actions = el("div", "provider-actions-row");
    const saveBtn = el("button", "btn btn-primary btn-xs", state.providersBusy ? t("providersSaving") : t("providersSaveBtn"));
    saveBtn.type = "button";
    saveBtn.setAttribute("data-provider-action", "save");
    saveBtn.disabled = state.providersBusy;
    saveBtn.addEventListener("click", (function (provId, mInp, aSel, kInp, eInp, bInp, lChk, hasKey, localFlag) {
      return function () {
        const modelVal = mInp.value.trim();
        const baseVal = bInp.value.trim();
        const body = {
          provider: provId,
          model: modelVal || undefined,
          base_url: baseVal,
          sync_router: true,
        };
        const draftPatch = { model: mInp.value, base_url: bInp.value };
        if (lChk) {
          body.allow_local = Boolean(lChk.checked);
          draftPatch.allow_local = Boolean(lChk.checked);
        }
        if (localFlag) {
          body.auth_source = "local";
          body.allow_local = true;
          draftPatch.auth_source = "local";
        } else {
          const src = aSel.value;
          body.auth_source = src;
          draftPatch.auth_source = src;
          if (src === "stored_key") {
            const kv = kInp.value.trim();
            if (!kv && !hasKey) {
              showToast(t("providersKeyRequired"), "warn");
              return;
            }
            if (kv) body.api_key = kv;
          } else if (src === "env_var") {
            body.api_key_env = eInp.value.trim();
            draftPatch.api_key_env = eInp.value;
          }
        }
        // Save non-secret draft ONLY (never api_key) so rejected saves preserve user input.
        saveProviderDraft(provId, draftPatch);
        configureApiProvider(body, kInp);
      };
    })(provKey, modelInput, authSel, keyInput, envInput, baseInput, localChk, ap.has_stored_key === true, isOllamaOnly));
    actions.appendChild(saveBtn);

    const useBotBtn = el("button", "btn btn-ghost btn-xs", t("providersUseBotBtn"));
    useBotBtn.type = "button";
    useBotBtn.setAttribute("data-provider-action", "use-bot");
    useBotBtn.disabled = state.providersBusy || !ap.available || !getSelectedBotObj();
    useBotBtn.addEventListener("click", (function (provId, mInp) {
      return function () {
        selectUnifiedProvider({
          provider: provId,
          model: mInp.value.trim() || undefined,
          bot: state.selectedBot,
          sync_router: false,
        });
      };
    })(provKey, modelInput));
    actions.appendChild(useBotBtn);

    const primaryBtn = el("button", "btn btn-ghost btn-xs", t("providersSetPrimaryBtn"));
    primaryBtn.type = "button";
    primaryBtn.setAttribute("data-provider-action", "primary");
    primaryBtn.disabled = state.providersBusy || !ap.available;
    primaryBtn.addEventListener("click", (function (provId, mInp) {
      return function () {
        selectUnifiedProvider({
          provider: provId,
          model: mInp.value.trim() || undefined,
          sync_router: true,
        });
      };
    })(provKey, modelInput));
    actions.appendChild(primaryBtn);

    if (ap.configured) {
      const rmBtn = el("button", "btn btn-ghost btn-xs", state.providersBusy ? t("providersRemoving") : t("providersRemoveBtn"));
      rmBtn.type = "button";
      rmBtn.setAttribute("data-provider-action", "remove");
      rmBtn.disabled = state.providersBusy;
      rmBtn.addEventListener("click", (function (provId) {
        return function () {
          removeApiProvider(provId);
        };
      })(provKey));
      actions.appendChild(rmBtn);
    }

    card.appendChild(actions);
    return card;
  }

  function patchApiProvidersGrid(grid, apiList, forceAll, forceCard) {
    const existingByProvider = Object.create(null);
    const oldChildren = Array.prototype.slice.call(grid.children);
    for (let i = 0; i < oldChildren.length; i += 1) {
      const node = oldChildren[i];
      const pid = node.getAttribute("data-provider-card");
      if (pid) existingByProvider[pid] = node;
    }
    const desiredIds = new Set();
    const activeEl = document.activeElement;
    for (let i = 0; i < apiList.length; i += 1) {
      const ap = apiList[i];
      const pid = safeStr(ap.provider);
      desiredIds.add(pid);
      const existing = existingByProvider[pid] || null;
      const isFocused = Boolean(existing && activeEl && existing.contains(activeEl));
      if (existing && isFocused && !forceAll && forceCard !== pid) {
        // Keep focused card untouched during background SSE reloads so active typing is never lost.
        continue;
      }
      const nextCard = buildApiProviderCard(ap);
      if (existing) {
        grid.replaceChild(nextCard, existing);
      } else {
        grid.appendChild(nextCard);
      }
    }
    for (let i = 0; i < oldChildren.length; i += 1) {
      const node = oldChildren[i];
      const pid = node.getAttribute("data-provider-card");
      if (pid && !desiredIds.has(pid) && node.parentNode === grid) {
        grid.removeChild(node);
      }
    }
  }

  function applyProvidersPayload(data, opts) {
    if (!data || typeof data !== "object") return;
    state.providersVaultError = (typeof data.vault_error === "string" && data.vault_error) ? data.vault_error : null;
    if (data.oauth_providers && typeof data.oauth_providers === "object") {
      state.agents = data.oauth_providers;
    } else if (Array.isArray(data.oauth_agents)) {
      state.agents = {
        agents: data.oauth_agents.slice(),
        logged_in_agents: data.oauth_agents.filter(function (a) { return a && a.logged_in; }).map(function (a) { return a.agent; }),
        orca_available: false,
        total_available_models: 0,
        ready_router_profiles: []
      };
    }
    if (Array.isArray(data.api_providers)) {
      state.apiProviders = data.api_providers.slice();
    } else if (state.providersVaultError) {
      state.apiProviders = [];
    }
    if (data.router && typeof data.router === "object") {
      state.router = data.router;
    }
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection(opts);
    renderSidebar();
  }

  async function loadProviders(forceRefresh, opts) {
    const query = forceRefresh ? "?refresh=1" : "";
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers" + query);
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      const errMsg = extractErrMsg(res.data, res.status);
      showToast(errMsg, "error");
      if (res.data && typeof res.data === "object" && (res.data.vault_error || res.data.oauth_providers || Array.isArray(res.data.oauth_agents))) {
        const errPayload = Object.assign({}, res.data, {
          vault_error: safeStr(res.data.vault_error || errMsg),
          api_providers: []
        });
        applyProvidersPayload(errPayload, opts);
      } else if (!state.agents) {
        state.providersVaultError = errMsg;
        state.apiProviders = [];
        state.agents = {
          agents: [],
          logged_in_agents: [],
          orca_available: false,
          total_available_models: 0,
          ready_router_profiles: []
        };
        renderAgentsSection(opts);
      }
      return;
    }
    applyProvidersPayload(res.data, opts);
  }

  async function configureApiProvider(payload, keyInputEl) {
    if (state.providersBusy) return;
    state.providersBusy = true;
    updateProviderBusyButtons();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/configure", { method: "POST", body: payload });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.providersBusy = false;
      if (keyInputEl) {
        keyInputEl.value = "";
      }
      updateProviderBusyButtons();
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    clearProviderDraft(payload.provider);
    if (res.data && res.data.providers) {
      applyProvidersPayload(res.data.providers, { forceCard: payload.provider });
    } else {
      await loadProviders(false, { forceCard: payload.provider });
    }
    showToast(t("providersToastSaved") + safeStr(payload.provider), "success");
  }

  async function removeApiProvider(providerId) {
    if (state.providersBusy) return;
    state.providersBusy = true;
    updateProviderBusyButtons();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/remove", {
        method: "POST",
        body: { provider: providerId, sync_router: true },
      });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.providersBusy = false;
      updateProviderBusyButtons();
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    clearProviderDraft(providerId);
    if (res.data && res.data.providers) {
      applyProvidersPayload(res.data.providers, { forceCard: providerId });
    } else {
      await loadProviders(false, { forceCard: providerId });
    }
    showToast(t("providersToastRemoved") + safeStr(providerId), "success");
  }

  async function selectUnifiedProvider(payload) {
    if (state.providersBusy) return;
    state.providersBusy = true;
    updateProviderBusyButtons();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers/select", { method: "POST", body: payload });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.providersBusy = false;
      updateProviderBusyButtons();
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    if (res.data && Array.isArray(res.data.bots)) {
      state.bots = res.data.bots.slice();
    }
    if (res.data && res.data.providers) {
      applyProvidersPayload(res.data.providers);
    } else {
      await loadProviders(false);
    }
    const sel = res.data && res.data.selection ? res.data.selection : payload;
    showToast(t("providersToastSelected") + safeStr(sel.provider) + "/" + safeStr(sel.model || ""), "success");
  }

  function renderEvolveViews() {
    renderSkillsView(state.evolve);
    renderOntologyView(state.evolve);
    renderAgentsSection();
    renderJevView(state.evolve);
    renderCuaView(state.evolve);
    renderSidebar();
    renderTopbar();
  }

  function renderAll(forceScrollThread) {
    renderSidebar();
    renderTopbar();
    renderThread(forceScrollThread === true);
    renderTaskList();
    renderDetail();
    renderCodingPlanCard();
    renderEvolveViews();
  }

  async function loadAgents(forceRefresh) {
    const query = forceRefresh ? "?refresh=1" : "";
    let res = null;
    try {
      res = await apiFetch("/api/ui/agents" + query);
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    state.agents = res.data;
    if (res.data && res.data.router) {
      state.router = res.data.router;
    }
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection();
  }

  async function refreshAgents() {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/providers?refresh=1");
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderAgentsSection();
      return;
    }
    applyProvidersPayload(res.data);
    showToast(t("agentsToastRefreshed"), "success");
  }

  async function syncAgentsRouter() {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/agents/sync-router", { method: "POST", body: {} });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderAgentsSection();
      return;
    }
    if (res.data && res.data.agents) {
      state.agents = res.data.agents;
    }
    if (res.data && res.data.router) {
      state.router = res.data.router;
    }
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection();
    renderSidebar();
    showToast(t("agentsToastSynced"), "success");
  }

  async function selectAgentOption(payload) {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/agents/select", { method: "POST", body: payload });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderAgentsSection();
      return;
    }
    if (res.data && res.data.agents) {
      state.agents = res.data.agents;
    }
    if (res.data && res.data.router) {
      state.router = res.data.router;
    }
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection();
    renderSidebar();
    showToast(t("agentsToastSelected"), "success");
  }

  async function switchManagedAccount(agentId, accountId) {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/accounts/select", {
        method: "POST",
        body: { agent: agentId, account: accountId },
      });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderAgentsSection();
      return;
    }
    if (res.data && res.data.agents) {
      state.agents = res.data.agents;
      if (res.data.agents.router) {
        state.router = res.data.agents.router;
      }
    }
    state.modeSelectSig = "";
    syncSelectors();
    renderAgentsSection();
    renderSidebar();
    showToast(t("agentsAccountSwitched"), "success");
  }

  async function clearAccountCooldown(agentId, accountId) {
    if (state.agentsBusy) return;
    state.agentsBusy = true;
    renderAgentsSection();
    let res = null;
    try {
      res = await apiFetch("/api/ui/accounts/clear-cooldown", {
        method: "POST",
        body: { agent: agentId, account: accountId || undefined },
      });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.agentsBusy = false;
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderAgentsSection();
      return;
    }
    if (res.data && res.data.agents) {
      state.agents = res.data.agents;
      if (res.data.agents.router) {
        state.router = res.data.agents.router;
      }
    }
    renderAgentsSection();
    showToast(t("w2CooldownCleared"), "success");
  }

  async function saveJevBackend(payload) {
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/jev/backend", {
        method: "POST",
        body: payload,
      });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    showToast(t("w2JevBackendSaved"), "success");
    await loadEvolveOverview();
  }

  async function loadEvolveOverview() {
    const targetBot = state.selectedBot;
    const seq = ++state.evolveFetchSeq;
    const query = targetBot ? "?bot=" + encodeURIComponent(targetBot) : "";
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/overview" + query);
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    }
    if (seq !== state.evolveFetchSeq || targetBot !== state.selectedBot) {
      return;
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      state.evolve = null;
      renderEvolveViews();
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    if (targetBot && res.data && res.data.bot && res.data.bot !== targetBot) {
      return;
    }
    state.evolve = res.data;
    renderEvolveViews();
  }

  async function submitSkillDecision(botSlug, skillName, expectedSha, action, key) {
    if (!state.evolveOwnerChecks.get(key)) {
      showToast(t("evolveOwnerConfirmRequired"), "warn");
      return;
    }
    if (state.evolveBusy.has(key)) {
      return;
    }
    state.evolveBusy.add(key);
    renderSkillsView(state.evolve);
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/skills/decision", {
        method: "POST",
        body: {
          bot: botSlug,
          skill: skillName,
          action: action,
          owner_confirmed: true,
          expected_content_sha256: expectedSha
        }
      });
    } finally {
      state.evolveBusy.delete(key);
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderSkillsView(state.evolve);
      return;
    }
    state.evolveOwnerChecks.delete(key);
    showToast(t("evolveToastSkillDone") + skillName + " (" + action + ")", "success");
    await loadEvolveOverview();
  }

  async function submitSkillRestore(botSlug, batchId, expectedSha, key) {
    if (!state.evolveOwnerChecks.get(key)) {
      showToast(t("evolveOwnerConfirmRequired"), "warn");
      return;
    }
    if (state.evolveBusy.has(key)) {
      return;
    }
    state.evolveBusy.add(key);
    renderSkillsView(state.evolve);
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/skills/restore", {
        method: "POST",
        body: {
          bot: botSlug,
          batch_id: batchId,
          owner_confirmed: true,
          expected_content_sha256: expectedSha
        }
      });
    } finally {
      state.evolveBusy.delete(key);
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderSkillsView(state.evolve);
      return;
    }
    state.evolveOwnerChecks.delete(key);
    showToast(t("evolveToastRestored") + batchId, "success");
    await loadEvolveOverview();
  }

  async function submitOntologyRollback(botSlug, version, key) {
    if (state.evolveBusy.has(key)) {
      return;
    }
    state.evolveBusy.add(key);
    renderOntologyView(state.evolve);
    let res = null;
    try {
      res = await apiFetch("/api/ui/evolve/ontology/rollback", {
        method: "POST",
        body: { bot: botSlug, version: version }
      });
    } finally {
      state.evolveBusy.delete(key);
      state.pendingRollbackConfirmKey = null;
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderOntologyView(state.evolve);
      return;
    }
    showToast(t("evolveToastRollback") + version, "success");
    await loadEvolveOverview();
  }

  async function selectTask(taskId) {
    state.selectedTaskId = taskId;
    renderTaskList();
    renderThread(false);
    renderDetail();

    const res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)));
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    if (res.data && res.data.task) {
      upsertTask(res.data.task);
    }
    if (res.data && Array.isArray(res.data.events)) {
      state.taskEventsById.set(taskId, res.data.events);
    }
    if (state.selectedTaskId === taskId) {
      renderAll(false);
    }
  }

  async function confirmTask(taskId, choiceIndex) {
    if (state.pendingConfirm.has(taskId)) {
      return;
    }
    state.pendingConfirm.add(taskId);
    renderThread(false);
    renderTaskList();
    renderDetail();

    let res = null;
    try {
      res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)) + "/confirm", {
        method: "POST",
        body: { choice_index: choiceIndex }
      });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.pendingConfirm.delete(taskId);
    }

    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderThread(false);
      renderTaskList();
      renderDetail();
      return;
    }
    if (res.data && res.data.task) {
      upsertTask(res.data.task);
    }
    applyCounts(null);
    showToast(t("toastConfirmSent") + taskId, "success");
    renderAll(false);
    if (state.selectedTaskId === taskId) {
      selectTask(taskId);
    }
  }

  async function cancelTask(taskId) {
    if (state.pendingCancel.has(taskId)) {
      return;
    }
    state.pendingCancel.add(taskId);
    renderThread(false);
    renderTaskList();
    renderDetail();

    let res = null;
    try {
      res = await apiFetch("/api/ui/tasks/" + encodeURIComponent(String(taskId)) + "/cancel", {
        method: "POST",
        body: { reason: t("reasonCancelledUi") }
      });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.pendingCancel.delete(taskId);
    }

    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      renderThread(false);
      renderTaskList();
      renderDetail();
      return;
    }
    if (res.data && res.data.task) {
      upsertTask(res.data.task);
    }
    applyCounts(null);
    showToast(t("toastTaskCancelled") + taskId, "success");
    renderAll(false);
  }

  function updateBotConfig(patch) {
    const bot = getSelectedBotObj();
    if (!bot) {
      return Promise.resolve(false);
    }
    const targetSlug = bot.slug;
    state.pendingConfigCount += 1;
    const run = async function () {
      let res = null;
      try {
        res = await apiFetch("/api/ui/bots/" + encodeURIComponent(targetSlug) + "/config", {
          method: "POST",
          body: patch
        });
      } catch (_err) {
        res = { ok: false, status: 0, data: { error: t("networkError") } };
      }
      if (res.status === 401) {
        showAuthOverlay(t("authErr401"));
        return false;
      }
      if (!res.ok) {
        showToast(extractErrMsg(res.data, res.status), "error");
        syncSelectors();
        return false;
      }
      const data = res.data || {};
      if (data.bot && typeof data.bot === "object") {
        for (let i = 0; i < state.bots.length; i += 1) {
          if (state.bots[i].slug === targetSlug) {
            state.bots[i] = data.bot;
            break;
          }
        }
      } else {
        let curBot = null;
        for (let i = 0; i < state.bots.length; i += 1) {
          if (state.bots[i].slug === targetSlug) {
            curBot = state.bots[i];
            break;
          }
        }
        if (curBot) {
          if (data.execution_mode !== undefined) curBot.execution_mode = data.execution_mode;
          if (data.effective_thinking !== undefined) curBot.effective_thinking = data.effective_thinking;
          if (data.thinking_source !== undefined) curBot.thinking_source = data.thinking_source;
          if (patch.thinking !== undefined) curBot.thinking = patch.thinking;
        }
      }
      state.modeSelectSig = "";
      state.thinkingSelectSig = "";
      syncSelectors();
      renderSidebar();
      renderTopbar();
      showToast(t("toastConfigUpdated"), "success");
      return true;
    };
    const next = state.pendingConfigPromise.then(run, run);
    state.pendingConfigPromise = next.then(
      function () { state.pendingConfigCount = Math.max(0, state.pendingConfigCount - 1); },
      function () { state.pendingConfigCount = Math.max(0, state.pendingConfigCount - 1); }
    );
    return next;
  }

  async function resetChat() {
    const bot = getSelectedBotObj();
    if (!bot) {
      return;
    }
    dom.resetChatBtn.disabled = true;
    let res = null;
    try {
      res = await apiFetch("/api/ui/bots/" + encodeURIComponent(bot.slug) + "/reset-chat", {
        method: "POST",
        body: {}
      });
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      dom.resetChatBtn.disabled = !getSelectedBotObj();
    }

    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    const resetId = res.data && res.data.reset_after_task_id !== undefined
      ? Number(res.data.reset_after_task_id)
      : 0;
    bot.reset_after_task_id = resetId;
    state.replyParentId = null;
    state.parentCleared = false;
    state.parentClearedAfterId = 0;
    renderThread(false);
    showToast(t("toastChatReset") + resetId, "success");
  }

  async function submitPrompt() {
    if (state.composerBusy) {
      return;
    }
    const initialBot = getSelectedBotObj();
    if (!initialBot) {
      showToast(t("toastNoBot"), "warn");
      return;
    }
    const prompt = dom.promptInput.value.trim();
    if (!prompt) {
      showToast(t("toastEmptyPrompt"), "warn");
      return;
    }

    state.composerBusy = true;
    dom.sendBtn.disabled = true;
    const isCoding = state.composerRole === "coding";
    dom.sendBtn.textContent = isCoding ? t("codingRunning") : t("sending");

    let res = null;
    try {
      while (state.pendingConfigCount > 0) {
        await state.pendingConfigPromise;
      }
      if (!state.authenticated) {
        return;
      }
      const bot = getSelectedBotObj();
      if (!bot) {
        showToast(t("toastNoBot"), "warn");
        return;
      }

      if (isCoding) {
        const ws = dom.codingWorkspaceInput.value.trim();
        const defaultWs = safeStr(bot.coding_workspace || bot.workspace || "").trim();
        if (!ws && !defaultWs) {
          showToast(t("codingWorkspaceRequired"), "warn");
          dom.codingWorkspaceInput.focus();
          return;
        }
        const codePayload = {
          bot: bot.slug,
          prompt: prompt,
          dry_run: state.executor.dry_run ? true : Boolean(dom.dryRunCheckbox.checked)
        };
        // Omit `workspace` when the user leaves the scrubbed display placeholder untouched
        // so the server resolves the bot's real stored canonical workspace.
        if (ws && ws !== defaultWs) {
          codePayload.workspace = ws;
        }
        const parentId = resolveComposerParentId();
        if (parentId !== null) {
          codePayload.parent_task_id = parentId;
        }
        const selectedThinking = dom.thinkingSelect.value;
        if (selectedThinking) {
          codePayload.thinking = selectedThinking;
        }
        const modeVal = state.customPinnedOpen ? safeStr(bot.execution_mode) : dom.modeSelect.value;
        if (modeVal && modeVal.indexOf("agent:") === 0) {
          const rest = modeVal.slice(6);
          const slashIdx = rest.indexOf("/");
          if (slashIdx > 0) {
            codePayload.agent = rest.slice(0, slashIdx);
            codePayload.model = rest.slice(slashIdx + 1);
          } else if (rest) {
            codePayload.agent = rest;
          }
        }
        res = await apiFetch("/api/ui/code", {
          method: "POST",
          body: codePayload
        });
      } else {
        const payload = {
          bot: bot.slug,
          prompt: prompt,
          dry_run: state.executor.dry_run ? true : Boolean(dom.dryRunCheckbox.checked)
        };
        const parentId = resolveComposerParentId();
        if (parentId !== null) {
          payload.parent_task_id = parentId;
        }
        const selectedThinking = dom.thinkingSelect.value;
        if (selectedThinking) {
          payload.thinking = selectedThinking;
        }
        const modeVal = state.customPinnedOpen ? safeStr(bot.execution_mode) : dom.modeSelect.value;
        if (modeVal && modeVal !== CUSTOM_PINNED_VALUE && modeVal !== "auto") {
          // Omit router:default (for both explicit router bots and bots inheriting router.json)
          // so live JEV route-model runs instead of forcing an explicit profile override.
          if (modeVal !== "router:default") {
            payload.mode = modeVal;
          }
        }
        if (dom.requireConfirmCheckbox.checked) {
          payload.require_confirm = true;
        }

        res = await apiFetch("/api/ui/tasks", {
          method: "POST",
          body: payload
        });
      }
    } catch (_err) {
      res = { ok: false, status: 0, data: { error: t("networkError") } };
    } finally {
      state.composerBusy = false;
      dom.sendBtn.disabled = false;
      dom.sendBtn.textContent = state.composerRole === "coding" ? t("codingSend") : t("send");
    }

    if (!res) {
      return;
    }
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return;
    }
    dom.promptInput.value = "";
    state.replyParentId = null;
    state.parentCleared = false;
    if (isCoding) {
      if (res.data && res.data.task) {
        const task = res.data.task;
        upsertTask(task);
        state.selectedTaskId = task.id;
        state.lastCodingPlan = null;
        applyCounts(null);
        showToast(t("codingNeedsConfirmToast") + task.id, "warn");
      } else if (res.data && res.data.dry_run && res.data.result) {
        state.lastCodingPlan = res.data.result;
        showToast(t("codingDryRunToast"), "success");
      } else {
        state.lastCodingPlan = null;
        showToast(t("codingDoneToast"), "success");
      }
    } else if (res.data && res.data.task) {
      const task = res.data.task;
      upsertTask(task);
      state.selectedTaskId = task.id;
      applyCounts(null);
      showToast(t("toastTaskCreated") + task.id, "success");
    }
    renderAll(true);
    dom.promptInput.focus();
  }

  function openCustomPinned() {
    state.customPinnedOpen = true;
    const bot = getSelectedBotObj();
    const cur = bot ? safeStr(bot.execution_mode) : "";
    dom.customPinnedInput.value = cur.indexOf("pinned:") === 0 ? cur.slice(7) : "";
    dom.customPinnedWrap.hidden = false;
    dom.customPinnedInput.focus();
  }

  function closeCustomPinned() {
    state.customPinnedOpen = false;
    dom.customPinnedWrap.hidden = true;
    const bot = getSelectedBotObj();
    if (bot && bot.execution_mode) {
      dom.modeSelect.value = bot.execution_mode;
    }
  }

  async function applyCustomPinned() {
    let raw = dom.customPinnedInput.value.trim();
    if (raw.indexOf("pinned:") === 0) {
      raw = raw.slice(7).trim();
    }
    const slashIdx = raw.indexOf("/");
    if (!raw || /\s/.test(raw) || slashIdx <= 0 || slashIdx >= raw.length - 1) {
      showToast(t("customPinnedInvalid"), "warn");
      dom.customPinnedInput.focus();
      return;
    }
    dom.customPinnedApply.disabled = true;
    let ok = false;
    try {
      ok = await updateBotConfig({ mode: "pinned:" + raw });
    } finally {
      dom.customPinnedApply.disabled = false;
    }
    if (ok) {
      state.customPinnedOpen = false;
      dom.customPinnedWrap.hidden = true;
    }
  }

  function handleSseJson(eventName, rawData) {
    let payload = null;
    try {
      payload = JSON.parse(rawData);
    } catch (_err) {
      return;
    }
    if (eventName === "snapshot") {
      applySnapshot(payload, true);
      return;
    }
    if (eventName === "task_update" || eventName === "needs_confirm") {
      if (payload.task) {
        upsertTask(payload.task);
      }
      if (payload.task && payload.event) {
        appendTaskEvent(payload.task.id, payload.event);
      }
      if (payload.counts) {
        applyCounts(payload.counts);
      } else {
        applyCounts(null);
      }
      if (eventName === "needs_confirm" && payload.task && !state.notifiedConfirmIds.has(payload.task.id)) {
        state.notifiedConfirmIds.add(payload.task.id);
        showToast(t("toastNeedsConfirm") + payload.task.id, "warn");
      }
      renderAll(false);
      return;
    }
    if (eventName === "bot_update") {
      applySnapshot(payload, false);
      loadProviders(false);
      return;
    }
    if (eventName === "evolve_update") {
      if (state.selectedBot && payload && payload.bot !== state.selectedBot) {
        return;
      }
      state.evolve = payload;
      renderEvolveViews();
      return;
    }
    if (eventName === "item_updated") {
      if (payload && payload.counts) {
        state.itemCounts = payload.counts;
      }
      renderTopbar();
      if (state.activeView === "items") {
        loadItemsView();
      }
      return;
    }
    if (eventName === "worker_updated" || eventName === "mail_received") {
      if (state.activeView === "orch") {
        loadOrchView();
      }
      return;
    }
    if (eventName === "automation_fired") {
      if (state.activeView === "automations") {
        loadAutomationsView();
      }
      return;
    }
    if (eventName === "ping") {
      if (state.sseStatus !== "live") {
        updateSseBadge("live");
      }
    }
  }

  function scheduleSseReconnect() {
    if (!state.authenticated || state.sseRetryTimer !== null) {
      return;
    }
    const exp = Math.min(SSE_MAX_BACKOFF_MS, SSE_BASE_BACKOFF_MS * Math.pow(2, state.sseAttempt));
    const jitter = Math.floor(Math.random() * 400);
    state.sseAttempt += 1;
    state.sseRetryTimer = window.setTimeout(function () {
      state.sseRetryTimer = null;
      if (state.authenticated) {
        connectSse();
      }
    }, exp + jitter);
  }

  async function probeStateAfterSseError() {
    if (state.sseProbing || !state.authenticated) {
      return;
    }
    state.sseProbing = true;
    try {
      const res = await apiFetch("/api/ui/state");
      if (res.status === 401 || res.status === 403) {
        if (res.status === 401) {
          showAuthOverlay(t("authErr401"));
        } else {
          updateSseBadge("disconnected");
        }
        return;
      }
      if (res.ok && res.data) {
        applySnapshot(res.data, false);
      }
      scheduleSseReconnect();
    } catch (_err) {
      scheduleSseReconnect();
    } finally {
      state.sseProbing = false;
    }
  }

  function connectSse() {
    closeSse();
    if (!state.authenticated) {
      return;
    }
    updateSseBadge(state.sseAttempt > 0 ? "reconnecting" : "connecting");
    const sseUrl = state.selectedBot
      ? ("/api/ui/events?bot=" + encodeURIComponent(state.selectedBot))
      : "/api/ui/events";
    const source = new EventSource(sseUrl);
    state.sseSource = source;

    source.addEventListener("open", function () {
      state.sseAttempt = 0;
      updateSseBadge("live");
    });

    ["snapshot", "task_update", "needs_confirm", "bot_update", "evolve_update", "item_updated", "worker_updated", "automation_fired", "mail_received", "ping"].forEach(function (evtName) {
      source.addEventListener(evtName, function (e) {
        if (typeof e.data === "string") {
          handleSseJson(evtName, e.data);
        }
      });
    });

    source.addEventListener("error", function () {
      if (state.sseSource !== source) {
        return;
      }
      source.close();
      state.sseSource = null;
      updateSseBadge("reconnecting");
      probeStateAfterSseError();
    });
  }

  async function loadTasksInitial() {
    const res = await apiFetch("/api/ui/tasks?limit=150");
    if (res.status === 401) {
      showAuthOverlay(t("authErr401"));
      return false;
    }
    if (!res.ok) {
      showToast(extractErrMsg(res.data, res.status), "error");
      return true;
    }
    if (res.data && Array.isArray(res.data.tasks)) {
      state.tasksById.clear();
      for (let i = 0; i < res.data.tasks.length; i += 1) {
        upsertTask(res.data.tasks[i]);
      }
    }
    if (res.data && res.data.counts) {
      applyCounts(res.data.counts);
    }
    renderAll(true);
    return true;
  }

  async function bootstrapSession() {
    updateSseBadge("connecting");
    try {
      const res = await apiFetch("/api/ui/state");
      if (res.status === 401) {
        showAuthOverlay("");
        return;
      }
      if (!res.ok) {
        showToast(extractErrMsg(res.data, res.status), "error");
        updateSseBadge("disconnected");
        return;
      }
      hideAuthOverlay();
      applySnapshot(res.data, false);
      const ok = await loadTasksInitial();
      if (ok && state.authenticated) {
        connectSse();
        loadEvolveOverview();
        loadProviders(false);
        loadItemsView();
        loadOrchView();
        loadAutomationsView();
      }
    } catch (_err) {
      updateSseBadge("disconnected");
      showToast(t("toastLoadFailed"), "error");
    }
  }

  function isEditableElement(target) {
    if (!target || !target.tagName) return false;
    const tag = target.tagName.toUpperCase();
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
  }

  function bindEvents() {
    dom.authForm.addEventListener("submit", async function (e) {
      e.preventDefault();
      const token = dom.authTokenInput.value.trim();
      dom.authTokenInput.value = "";
      if (!token) {
        dom.authError.textContent = t("authErrEmpty");
        dom.authError.hidden = false;
        dom.authTokenInput.focus();
        return;
      }
      dom.authSubmitBtn.disabled = true;
      dom.authSubmitBtn.textContent = t("authSubmitting");
      dom.authError.hidden = true;
      try {
        const res = await apiFetch("/api/ui/auth", {
          method: "POST",
          body: { token: token }
        });
        if (res.ok) {
          if (res.data && typeof res.data.csrf_token === "string" && res.data.csrf_token) {
            state.csrfToken = res.data.csrf_token;
          }
          hideAuthOverlay();
          await bootstrapSession();
        } else if (res.status === 401) {
          dom.authError.textContent = t("authErr401");
          dom.authError.hidden = false;
          dom.authTokenInput.focus();
        } else if (res.status === 429) {
          dom.authError.textContent = t("authErr429");
          dom.authError.hidden = false;
        } else {
          dom.authError.textContent = extractErrMsg(res.data, res.status);
          dom.authError.hidden = false;
        }
      } catch (_err) {
        dom.authError.textContent = t("authErrGeneric");
        dom.authError.hidden = false;
      } finally {
        dom.authSubmitBtn.disabled = false;
        dom.authSubmitBtn.textContent = t("authSubmit");
      }
    });

    dom.logoutBtn.addEventListener("click", async function () {
      dom.logoutBtn.disabled = true;
      try {
        await apiFetch("/api/ui/logout", { method: "POST", body: {} });
      } catch (_err) {
        // clear local state regardless
      } finally {
        dom.logoutBtn.disabled = false;
      }
      clearSessionData();
      showAuthOverlay("");
      showToast(t("toastSignedOut"), "success");
    });

    // Navigation
    const navButtons = [
      dom.navChat,
      dom.navTasks,
      dom.navSkills,
      dom.navOntology,
      dom.navJev,
      dom.navCua,
      dom.navItems,
      dom.navOrch,
      dom.navAutomations,
      dom.navSessions,
      dom.navPlugins,
      dom.navTools,
      dom.navConnectors,
      dom.navWebhooks,
      dom.navSuggestions,
      dom.navMemory
    ];
    for (let i = 0; i < navButtons.length; i += 1) {
      const btn = navButtons[i];
      if (!btn) continue;
      btn.addEventListener("click", function () {
        setActiveView(btn.getAttribute("data-view"));
      });
    }

    dom.mobileMenuBtn.addEventListener("click", function () {
      if (state.drawerOpen) closeDrawer();
      else openDrawer();
    });
    dom.sidebarCloseBtn.addEventListener("click", closeDrawer);
    dom.sidebarBackdrop.addEventListener("click", closeDrawer);

    dom.inspectorCloseBtn.addEventListener("click", closeInspector);
    dom.inspectorBackdrop.addEventListener("click", closeInspector);

    dom.needsYouBtn.addEventListener("click", function () {
      const pendingSkills = (state.evolve && state.evolve.skills && Array.isArray(state.evolve.skills.pending_confirm))
        ? state.evolve.skills.pending_confirm.length
        : 0;
      const pendingItems = Number(state.itemCounts && state.itemCounts.needs_you || 0);
      if (pendingItems > 0) {
        state.itemFilter = "needs_you";
        setActiveView("items");
      } else if (Number(state.counts.needs_confirm || 0) > 0) {
        state.filter = "needs_confirm";
        setActiveView("tasks");
        renderTaskList();
      } else if (pendingSkills > 0) {
        setActiveView("skills");
      } else {
        showToast(t("toastNoPending"), "warn");
      }
    });

    dom.globalRefreshBtn.addEventListener("click", async function () {
      if (!state.authenticated) return;
      const res = await apiFetch("/api/ui/state");
      if (res.status === 401) {
        showAuthOverlay(t("authErr401"));
        return;
      }
      if (res.ok && res.data) {
        applySnapshot(res.data, false);
      }
      await loadTasksInitial();
      await loadEvolveOverview();
      await loadProviders(false);
      await loadItemsView();
      await loadOrchView();
      await loadAutomationsView();
    });

    dom.modeSelect.addEventListener("change", function () {
      const val = dom.modeSelect.value;
      if (val === CUSTOM_PINNED_VALUE) {
        openCustomPinned();
        return;
      }
      state.customPinnedOpen = false;
      dom.customPinnedWrap.hidden = true;
      if (val) {
        updateBotConfig({ mode: val });
      }
    });

    dom.customPinnedApply.addEventListener("click", applyCustomPinned);
    dom.customPinnedCancel.addEventListener("click", closeCustomPinned);
    dom.customPinnedInput.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Enter") {
        e.preventDefault();
        applyCustomPinned();
      } else if (e.key === "Escape") {
        e.preventDefault();
        closeCustomPinned();
      }
    });

    dom.thinkingSelect.addEventListener("change", function () {
      const val = dom.thinkingSelect.value;
      updateBotConfig({ thinking: val ? val : null });
    });

    dom.langToggle.addEventListener("click", function () {
      state.lang = state.lang === "en" ? "ko" : "en";
      safeStorageSet(STORAGE_LANG_KEY, state.lang);
      applyStaticI18n();
      renderAll(false);
      renderAgentsSection({ forceAll: true });
      renderItemsView();
      renderOrchView();
      renderAutomationsView();
      renderSessionsView();
      renderPluginsView();
      renderToolsSkillsView();
    });

    dom.themeToggle.addEventListener("click", function () {
      applyTheme(state.theme === "dark" ? "light" : "dark", true);
    });

    dom.taskSearchInput.addEventListener("input", function () {
      state.searchQuery = dom.taskSearchInput.value;
      renderTaskList();
    });

    dom.roleChatBtn.addEventListener("click", function () {
      state.composerRole = "chat";
      state.modeSelectSig = "";
      syncSelectors();
      syncComposerRoleUi();
    });

    dom.roleCodingBtn.addEventListener("click", function () {
      state.composerRole = "coding";
      state.modeSelectSig = "";
      syncSelectors();
      syncComposerRoleUi();
    });

    dom.composerParentClear.addEventListener("click", function () {
      let maxId = 0;
      const bot = getSelectedBotObj();
      if (bot) {
        state.tasksById.forEach(function (task) {
          if (task && task.bot_slug === bot.slug) {
            const tid = Number(task.id || 0);
            if (tid > maxId) {
              maxId = tid;
            }
          }
        });
      }
      state.replyParentId = null;
      state.parentCleared = true;
      state.parentClearedAfterId = maxId;
      renderComposerParentBar();
    });

    dom.composerForm.addEventListener("submit", function (e) {
      e.preventDefault();
      submitPrompt();
    });

    dom.promptInput.addEventListener("keydown", function (e) {
      if (e.isComposing || e.keyCode === 229) return;
      if (e.key === "Enter" && !e.shiftKey) {
        e.preventDefault();
        submitPrompt();
      }
    });

    dom.resetChatBtn.addEventListener("click", resetChat);

    window.addEventListener("resize", function () {
      if (window.innerWidth >= 1024 && state.drawerOpen) {
        closeDrawer();
      } else {
        syncModalInert();
      }
      const isNarrow = window.innerWidth <= 680;
      if (isNarrow !== state.lastWasNarrowMobile) {
        state.lastWasNarrowMobile = isNarrow;
        renderThread(false);
      }
    });

    // Keyboard shortcuts: 1-6 switch views when outside inputs/modals, Tab traps inside modal, Escape closes overlays
    document.addEventListener("keydown", function (e) {
      if (!dom.authOverlay.hidden) {
        if (e.key === "Tab") {
          trapModalTab(e, dom.authOverlay.querySelector(".auth-card") || dom.authOverlay);
        }
        return;
      }
      if (e.key === "Tab") {
        if (state.inspectorOpen) {
          trapModalTab(e, dom.inspectorDrawer);
        } else if (state.drawerOpen && window.innerWidth < 1024) {
          trapModalTab(e, dom.navSidebar);
        }
        return;
      }
      if (e.key === "Escape") {
        if (state.customPinnedOpen) {
          closeCustomPinned();
        } else if (state.pendingRollbackConfirmKey) {
          state.pendingRollbackConfirmKey = null;
          renderOntologyView(state.evolve);
        } else if (state.inspectorOpen) {
          closeInspector();
        } else if (state.drawerOpen) {
          closeDrawer();
        }
        return;
      }
      if (state.inspectorOpen || state.drawerOpen || state.customPinnedOpen) {
        return;
      }
      if (e.metaKey || e.ctrlKey || e.altKey || e.shiftKey || isEditableElement(e.target)) {
        return;
      }
      const idx = ["1", "2", "3", "4", "5", "6", "7", "8", "9"].indexOf(e.key);
      if (idx >= 0) {
        e.preventDefault();
        setActiveView(VIEWS[idx]);
      }
    });
    syncModalInert();
  }

  // ---------------- Wave 1: Items, Worktrees & Workers, Automations ----------------
  async function loadItemsView() {
    const res = await apiFetch("/v1/items?limit=100");
    if (!res.ok || !res.data) return;
    state.items = Array.isArray(res.data.items) ? res.data.items : [];
    if (res.data.counts) {
      state.itemCounts = res.data.counts;
    }
    const details = new Map();
    for (let i = 0; i < state.items.length; i += 1) {
      const it = state.items[i];
      if (it.status === "needs_you") {
        const d = await apiFetch("/v1/items/" + it.id);
        if (d.ok && d.data) details.set(it.id, d.data);
      }
    }
    state.itemDetailsById = details;
    renderTopbar();
    renderItemsView();
  }

  function renderItemsView() {
    if (!dom.itemsContent) return;
    clearNode(dom.itemsContent);
    if (dom.itemsTotalPill) dom.itemsTotalPill.textContent = String(state.items.length);

    const topPanel = el("div", "w1-panel");
    const filterRow = el("div", "w1-form-row");
    const filters = [
      ["all", t("w1FilterAll")],
      ["needs_you", t("w1NeedsYou")],
      ["working", t("w1Working")],
      ["waiting", t("w1Waiting")],
      ["planned", t("w1Planned")],
      ["done", t("w1Done")],
      ["canceled", t("w1Canceled")]
    ];
    for (let i = 0; i < filters.length; i += 1) {
      const fk = filters[i][0];
      const lbl = filters[i][1];
      const btn = el("button", "btn btn-sm " + (state.itemFilter === fk ? "btn-primary" : "btn-ghost"), lbl);
      btn.type = "button";
      btn.setAttribute("data-item-filter", fk);
      btn.addEventListener("click", function () {
        state.itemFilter = fk;
        renderItemsView();
      });
      filterRow.appendChild(btn);
    }
    topPanel.appendChild(filterRow);

    const createRow = el("form", "w1-form-row");
    const titleInp = el("input", "text-input");
    titleInp.type = "text";
    titleInp.placeholder = t("w1ItemTitlePlaceholder");
    titleInp.required = true;
    const createBtn = el("button", "btn btn-primary btn-sm", t("w1CreateItem"));
    createBtn.type = "submit";
    createRow.appendChild(titleInp);
    createRow.appendChild(createBtn);
    createRow.addEventListener("submit", async function (e) {
      e.preventDefault();
      const title = titleInp.value.trim();
      if (!title) return;
      const res = await apiFetch("/v1/items", {
        method: "POST",
        body: { bot: state.selectedBot || "secretary", title: title, status: "planned" }
      });
      if (res.ok) {
        titleInp.value = "";
        await loadItemsView();
      } else {
        showToast(extractErrMsg(res.data, res.status), "error");
      }
    });
    topPanel.appendChild(createRow);
    dom.itemsContent.appendChild(topPanel);

    const filtered = state.items.filter(function (it) {
      return state.itemFilter === "all" || it.status === state.itemFilter;
    });
    if (filtered.length === 0) {
      dom.itemsContent.appendChild(el("div", "empty-state", t("w1Empty")));
      return;
    }

    for (let i = 0; i < filtered.length; i += 1) {
      const it = filtered[i];
      const card = el("div", "w1-card" + (it.status === "needs_you" ? " is-needs-you" : ""));
      card.setAttribute("data-item-id", String(it.id));
      card.setAttribute("data-item-status", it.status);

      const head = el("div", "w1-card-head");
      const left = el("div", "w1-meta-row");
      left.appendChild(el("span", "task-id", "#" + it.id));
      left.appendChild(el("span", "w1-badge" + (it.status === "needs_you" ? " is-unverifiable" : it.status === "working" ? " is-live" : ""), it.status));
      left.appendChild(el("span", "meta-pill is-bot", "@" + safeStr(it.bot_slug)));
      left.appendChild(el("span", "w1-mono", "v" + it.version));
      head.appendChild(left);

      const right = el("div", "w1-meta-row");
      if (it.status !== "done" && it.status !== "canceled") {
        const doneBtn = el("button", "btn btn-ghost btn-xs", t("w1MarkDone"));
        doneBtn.type = "button";
        doneBtn.setAttribute("data-item-done", String(it.id));
        doneBtn.addEventListener("click", async function () {
          const res = await apiFetch("/v1/items/" + it.id + "/done", {
            method: "POST",
            body: { expected_version: it.version }
          });
          if (res.ok) {
            state.itemErrorsById.delete(it.id);
            state.itemBlockedCloseById.delete(it.id);
            await loadItemsView();
          } else if (res.data && res.data.code === "close_blocked") {
            state.itemBlockedCloseById.set(it.id, "done");
            state.itemErrorsById.set(
              it.id,
              "Blocked: workers=" + (res.data.active_workers || 0) +
                ", waits=" + (res.data.pending_waits || 0) +
                ", open_prs=" + (res.data.open_prs || 0)
            );
            renderItemsView();
          } else {
            const msg = (res.data && res.data.code === "version_conflict")
              ? t("w1VersionConflict")
              : JSON.stringify(res.data || {});
            state.itemErrorsById.set(it.id, msg);
            renderItemsView();
          }
        });
        const cancelBtn = el("button", "btn btn-ghost btn-xs", t("w1MarkCancel"));
        cancelBtn.type = "button";
        cancelBtn.setAttribute("data-item-cancel", String(it.id));
        cancelBtn.addEventListener("click", async function () {
          const res = await apiFetch("/v1/items/" + it.id + "/cancel", {
            method: "POST",
            body: { expected_version: it.version }
          });
          if (res.ok) {
            state.itemErrorsById.delete(it.id);
            state.itemBlockedCloseById.delete(it.id);
            await loadItemsView();
          } else if (res.data && res.data.code === "close_blocked") {
            state.itemBlockedCloseById.set(it.id, "cancel");
            state.itemErrorsById.set(
              it.id,
              "Blocked: workers=" + (res.data.active_workers || 0) +
                ", waits=" + (res.data.pending_waits || 0) +
                ", open_prs=" + (res.data.open_prs || 0)
            );
            renderItemsView();
          } else {
            state.itemErrorsById.set(it.id, JSON.stringify(res.data || {}));
            renderItemsView();
          }
        });
        right.appendChild(doneBtn);
        right.appendChild(cancelBtn);
      }
      head.appendChild(right);
      card.appendChild(head);
      card.appendChild(el("div", "w1-question-prompt", safeStr(it.title)));
      if (it.waiting_note) {
        card.appendChild(el("div", "w1-meta-row", safeStr(it.waiting_note)));
      }
      const errMsg = state.itemErrorsById.get(it.id);
      if (errMsg) {
        card.appendChild(el("div", "w1-error-box", errMsg));
      }
      const blockedAction = state.itemBlockedCloseById.get(it.id);
      if (blockedAction && it.status !== "done" && it.status !== "canceled") {
        const fcForm = el("form", "w1-form-row");
        fcForm.setAttribute("data-force-close-form", String(it.id));
        const fcReason = el("input", "text-input");
        fcReason.type = "text";
        fcReason.placeholder = t("w1ForceReasonPlaceholder");
        fcReason.setAttribute("data-force-reason", String(it.id));
        fcReason.required = true;
        const fcBtn = el("button", "btn btn-primary btn-sm", t("w1ForceClose"));
        fcBtn.type = "submit";
        fcBtn.setAttribute("data-force-close-btn", String(it.id));
        fcForm.appendChild(fcReason);
        fcForm.appendChild(fcBtn);
        fcForm.addEventListener("submit", async function (e) {
          e.preventDefault();
          const reason = fcReason.value.trim();
          if (!reason) return;
          const res = await apiFetch("/v1/items/" + it.id + "/" + blockedAction, {
            method: "POST",
            body: { expected_version: it.version, force: true, reason: reason }
          });
          if (res.ok) {
            state.itemErrorsById.delete(it.id);
            state.itemBlockedCloseById.delete(it.id);
            await loadItemsView();
          } else {
            state.itemErrorsById.set(it.id, extractErrMsg(res.data, res.status));
            renderItemsView();
          }
        });
        card.appendChild(fcForm);
      }

      const detail = state.itemDetailsById.get(it.id);
      const openQs = (detail && Array.isArray(detail.questions))
        ? detail.questions.filter(function (q) { return q.status === "open"; })
        : [];
      if (it.status === "needs_you" && openQs.length > 0) {
        const qForm = el("form", "w1-question-box");
        qForm.setAttribute("data-decision-form", String(it.id));
        const inputs = [];
        for (let qi = 0; qi < openQs.length; qi += 1) {
          const q = openQs[qi];
          const qb = el("div", "w1-question-box");
          qb.appendChild(el("div", "w1-question-prompt", q.prompt));
          const optGrid = el("div", "w1-options-grid");
          const choiceEls = [];
          const opts = Array.isArray(q.options) ? q.options : [];
          for (let oi = 0; oi < opts.length; oi += 1) {
            const idx1 = oi + 1;
            const lbl = el("label", "w1-option-label");
            const inp = document.createElement("input");
            inp.type = q.multi ? "checkbox" : "radio";
            inp.name = "item_" + it.id + "_q_" + q.id;
            inp.value = String(idx1);
            if (q.recommended === idx1) inp.checked = true;
            lbl.appendChild(inp);
            lbl.appendChild(el("span", "", idx1 + ". " + opts[oi]));
            if (q.recommended === idx1) {
              lbl.appendChild(el("span", "w1-badge is-live", t("w1Recommended")));
            }
            optGrid.appendChild(lbl);
            choiceEls.push(inp);
          }
          const customInp = el("input", "text-input");
          customInp.type = "text";
          customInp.placeholder = t("w1CustomAnswer");
          qb.appendChild(optGrid);
          qb.appendChild(customInp);
          qForm.appendChild(qb);
          inputs.push({ qid: q.id, choiceEls: choiceEls, customInp: customInp });
        }
        const submitBtn = el("button", "btn btn-primary btn-sm", t("w1SubmitAnswers"));
        submitBtn.type = "submit";
        submitBtn.setAttribute("data-submit-answer", String(it.id));
        qForm.appendChild(submitBtn);
        qForm.addEventListener("submit", async function (e) {
          e.preventDefault();
          const answers = [];
          for (let k = 0; k < inputs.length; k += 1) {
            const row = inputs[k];
            const selected = [];
            for (let m = 0; m < row.choiceEls.length; m += 1) {
              if (row.choiceEls[m].checked) selected.push(Number(row.choiceEls[m].value));
            }
            const ct = row.customInp.value.trim();
            if (selected.length > 0 || ct) {
              answers.push({
                question_id: row.qid,
                selected_options: selected,
                custom_text: ct || null
              });
            }
          }
          const res = await apiFetch("/v1/items/" + it.id + "/answer", {
            method: "POST",
            body: { answers: answers, actor: "owner" }
          });
          if (res.ok) {
            state.itemErrorsById.delete(it.id);
            await loadItemsView();
          } else {
            state.itemErrorsById.set(it.id, extractErrMsg(res.data, res.status));
            renderItemsView();
          }
        });
        card.appendChild(qForm);
      }

      dom.itemsContent.appendChild(card);
    }
  }

  async function loadOrchView() {
    const [wtRes, wkRes, mailRes] = await Promise.all([
      apiFetch("/v1/worktrees"),
      apiFetch("/v1/orchestration/workers"),
      apiFetch("/v1/orchestration/mail?limit=50")
    ]);
    state.worktrees = (wtRes.ok && wtRes.data && Array.isArray(wtRes.data.worktrees)) ? wtRes.data.worktrees : [];
    state.workers = (wkRes.ok && wkRes.data && Array.isArray(wkRes.data.workers)) ? wkRes.data.workers : [];
    state.agentMail = (mailRes.ok && mailRes.data && Array.isArray(mailRes.data.mail)) ? mailRes.data.mail : [];
    renderOrchView();
  }

  function livenessBadgeClass(verdict) {
    if (verdict === "live") return "w1-badge is-live";
    if (verdict === "unverifiable") return "w1-badge is-unverifiable";
    return "w1-badge is-exited";
  }

  function livenessLabel(verdict) {
    if (verdict === "live") return t("w1Live");
    if (verdict === "unverifiable") return t("w1Unverifiable");
    return t("w1Exited");
  }

  function renderOrchView() {
    if (!dom.orchContent) return;
    // M14: capture active mail form focus & caret so SSE re-renders never wipe drafts.
    const activeEl = document.activeElement;
    const activeMailField = (activeEl && activeEl.getAttribute)
      ? activeEl.getAttribute("data-mail-field")
      : null;
    const activeSelStart = (activeMailField && typeof activeEl.selectionStart === "number")
      ? activeEl.selectionStart
      : null;
    const activeSelEnd = (activeMailField && typeof activeEl.selectionEnd === "number")
      ? activeEl.selectionEnd
      : null;

    clearNode(dom.orchContent);
    const liveCount = state.workers.filter(function (w) { return w.liveness === "live"; }).length;
    if (dom.orchLivePill) dom.orchLivePill.textContent = String(liveCount);
    if (dom.navOrchBadge) {
      dom.navOrchBadge.hidden = liveCount === 0;
      dom.navOrchBadge.textContent = String(liveCount);
    }

    const wtPanel = el("div", "w1-panel");
    const wtHead = el("div", "w1-panel-head");
    wtHead.appendChild(el("h3", "w1-panel-title", t("w1Worktrees")));
    const pruneBtn = el("button", "btn btn-ghost btn-xs", t("w1Prune"));
    pruneBtn.type = "button";
    pruneBtn.addEventListener("click", async function () {
      await apiFetch("/v1/worktrees/prune", { method: "POST", body: {} });
      await loadOrchView();
    });
    wtHead.appendChild(pruneBtn);
    wtPanel.appendChild(wtHead);

    if (state.worktrees.length === 0) {
      wtPanel.appendChild(el("div", "empty-state", t("w1Empty")));
    } else {
      for (let i = 0; i < state.worktrees.length; i += 1) {
        const wt = state.worktrees[i];
        const card = el("div", "w1-card");
        const meta = el("div", "w1-meta-row");
        meta.appendChild(el("strong", "", (wt.managed && wt.managed.name) || wt.path));
        if (wt.branch) meta.appendChild(el("span", "w1-badge", wt.branch));
        meta.appendChild(el("span", "w1-badge" + (wt.dirty ? " is-unverifiable" : " is-live"), wt.dirty ? t("w1Dirty") : t("w1Clean")));
        if (Array.isArray(wt.live_workers) && wt.live_workers.length > 0) {
          meta.appendChild(el("span", "w1-badge is-live", wt.live_workers.length + " live"));
        }
        card.appendChild(meta);
        card.appendChild(el("div", "w1-mono", wt.path));
        wtPanel.appendChild(card);
      }
    }
    dom.orchContent.appendChild(wtPanel);

    const wkPanel = el("div", "w1-panel");
    wkPanel.appendChild(el("h3", "w1-panel-title", t("w1Workers")));
    if (state.workers.length === 0) {
      wkPanel.appendChild(el("div", "empty-state", t("w1Empty")));
    } else {
      for (let i = 0; i < state.workers.length; i += 1) {
        const w = state.workers[i];
        const card = el("div", "w1-card");
        card.setAttribute("data-worker-liveness", w.liveness);
        const head = el("div", "w1-card-head");
        const meta = el("div", "w1-meta-row");
        meta.appendChild(el("span", "w1-mono", w.id));
        meta.appendChild(el("span", livenessBadgeClass(w.liveness), livenessLabel(w.liveness)));
        meta.appendChild(el("span", "w1-badge", w.state));
        meta.appendChild(el("span", "w1-badge", t("w1Depth") + " " + w.delegation_depth));
        head.appendChild(meta);
        if (w.state === "running" || w.state === "starting") {
          const stopBtn = el("button", "btn btn-ghost btn-xs", t("w1StopWorker"));
          stopBtn.type = "button";
          stopBtn.addEventListener("click", async function () {
            await apiFetch("/v1/orchestration/workers/" + w.id + "/stop", { method: "POST", body: {} });
            await loadOrchView();
          });
          head.appendChild(stopBtn);
        }
        card.appendChild(head);
        card.appendChild(el("div", "w1-mono", w.command + (w.liveness_reason ? " · " + w.liveness_reason : "")));
        wkPanel.appendChild(card);
      }
    }
    dom.orchContent.appendChild(wkPanel);

    const mailPanel = el("div", "w1-panel");
    mailPanel.appendChild(el("h3", "w1-panel-title", t("w1MailFeed")));
    const mailForm = el("form", "w1-form-row");
    const toInp = el("input", "text-input");
    toInp.placeholder = t("w1MailToPlaceholder");
    toInp.setAttribute("data-mail-field", "to");
    toInp.value = state.mailDraft.to;
    toInp.addEventListener("input", function () {
      state.mailDraft.to = toInp.value;
    });
    const subjInp = el("input", "text-input");
    subjInp.placeholder = t("w1MailSubjectPlaceholder");
    subjInp.setAttribute("data-mail-field", "subject");
    subjInp.value = state.mailDraft.subject;
    subjInp.addEventListener("input", function () {
      state.mailDraft.subject = subjInp.value;
    });
    const bodyInp = el("input", "text-input");
    bodyInp.placeholder = t("w1MailBodyPlaceholder");
    bodyInp.setAttribute("data-mail-field", "body");
    bodyInp.value = state.mailDraft.body;
    bodyInp.addEventListener("input", function () {
      state.mailDraft.body = bodyInp.value;
    });
    const sendBtn = el("button", "btn btn-primary btn-sm", t("w1SendMail"));
    sendBtn.type = "submit";
    mailForm.appendChild(toInp);
    mailForm.appendChild(subjInp);
    mailForm.appendChild(bodyInp);
    mailForm.appendChild(sendBtn);
    mailForm.addEventListener("submit", async function (e) {
      e.preventDefault();
      if (!state.mailDraft.subject.trim()) return;
      const res = await apiFetch("/v1/orchestration/mail/send", {
        method: "POST",
        body: {
          from: "owner",
          to: state.mailDraft.to.trim() || "@all",
          kind: "status",
          priority: "normal",
          subject: state.mailDraft.subject.trim(),
          body: state.mailDraft.body.trim()
        }
      });
      if (res.ok) {
        state.mailDraft = { to: "@all", subject: "", body: "" };
        await loadOrchView();
      } else {
        showToast(extractErrMsg(res.data, res.status), "error");
      }
    });
    mailPanel.appendChild(mailForm);

    if (state.agentMail.length === 0) {
      mailPanel.appendChild(el("div", "empty-state", t("w1Empty")));
    } else {
      for (let i = 0; i < state.agentMail.length; i += 1) {
        const m = state.agentMail[i];
        const card = el("div", "w1-card");
        const meta = el("div", "w1-meta-row");
        meta.appendChild(el("span", "w1-badge" + (m.priority === "urgent" ? " is-urgent" : m.priority === "high" ? " is-high" : ""), m.priority));
        meta.appendChild(el("span", "w1-badge", m.kind));
        meta.appendChild(el("span", "w1-mono", m.from_addr + " → " + m.to_addr));
        card.appendChild(meta);
        card.appendChild(el("strong", "", m.subject));
        card.appendChild(el("div", "w1-meta-row", m.body));
        mailPanel.appendChild(card);
      }
    }
    dom.orchContent.appendChild(mailPanel);
    // N8: restore focus and caret ONLY after mailPanel is attached to the live DOM.
    if (activeMailField) {
      const target = activeMailField === "to"
        ? toInp
        : activeMailField === "subject"
          ? subjInp
          : bodyInp;
      target.focus();
      if (activeSelStart !== null && activeSelEnd !== null) {
        try {
          target.setSelectionRange(activeSelStart, activeSelEnd);
        } catch (_err) {
          // ignore unsupported selectionRange
        }
      }
    }
  }

  async function loadAutomationsView() {
    const res = await apiFetch("/v1/automations");
    state.automations = (res.ok && res.data && Array.isArray(res.data.automations)) ? res.data.automations : [];
    renderAutomationsView();
  }

  function renderAutomationsView() {
    if (!dom.automationsContent) return;
    clearNode(dom.automationsContent);
    if (dom.automationsTotalPill) dom.automationsTotalPill.textContent = String(state.automations.length);
    if (dom.navAutomationsBadge) {
      const act = state.automations.filter(function (a) { return a.status === "active"; }).length;
      dom.navAutomationsBadge.hidden = act === 0;
      dom.navAutomationsBadge.textContent = String(act);
    }

    const createPanel = el("div", "w1-panel");
    const head = el("div", "w1-panel-head");
    head.appendChild(el("h3", "w1-panel-title", t("navAutomations")));
    const tickBtn = el("button", "btn btn-ghost btn-xs", t("w1TickNow"));
    tickBtn.type = "button";
    tickBtn.addEventListener("click", async function () {
      await apiFetch("/v1/automations/tick", { method: "POST", body: {} });
      await loadAutomationsView();
    });
    head.appendChild(tickBtn);
    createPanel.appendChild(head);

    const prForm = el("form", "w1-form-row");
    const prInp = el("input", "text-input");
    prInp.placeholder = t("w1WatchPrPlaceholder");
    const prBtn = el("button", "btn btn-primary btn-sm", t("w1WatchPr"));
    prBtn.type = "submit";
    prForm.appendChild(prInp);
    prForm.appendChild(prBtn);
    prForm.addEventListener("submit", async function (e) {
      e.preventDefault();
      if (!prInp.value.trim()) return;
      const res = await apiFetch("/v1/automations/watch-pr", {
        method: "POST",
        body: { bot: state.selectedBot || "secretary", pr: prInp.value.trim() }
      });
      if (res.ok) {
        prInp.value = "";
        await loadAutomationsView();
      } else {
        showToast(extractErrMsg(res.data, res.status), "error");
      }
    });
    createPanel.appendChild(prForm);

    const wfForm = el("form", "w1-form-row");
    const wfInp = el("input", "text-input");
    wfInp.placeholder = t("w1WatchWorkflowPlaceholder");
    const wfBtn = el("button", "btn btn-ghost btn-sm", t("w1WatchWorkflow"));
    wfBtn.type = "submit";
    wfForm.appendChild(wfInp);
    wfForm.appendChild(wfBtn);
    wfForm.addEventListener("submit", async function (e) {
      e.preventDefault();
      if (!wfInp.value.trim()) return;
      const res = await apiFetch("/v1/automations/watch-workflow", {
        method: "POST",
        body: { bot: state.selectedBot || "secretary", run_url: wfInp.value.trim() }
      });
      if (res.ok) {
        wfInp.value = "";
        await loadAutomationsView();
      } else {
        showToast(extractErrMsg(res.data, res.status), "error");
      }
    });
    createPanel.appendChild(wfForm);
    dom.automationsContent.appendChild(createPanel);

    if (state.automations.length === 0) {
      dom.automationsContent.appendChild(el("div", "empty-state", t("w1Empty")));
      return;
    }

    for (let i = 0; i < state.automations.length; i += 1) {
      const a = state.automations[i];
      const card = el("div", "w1-card");
      const h = el("div", "w1-card-head");
      const meta = el("div", "w1-meta-row");
      meta.appendChild(el("span", "w1-badge", a.kind));
      meta.appendChild(el("span", "w1-badge" + (a.status === "active" ? " is-live" : ""), a.status));
      if (a.once) meta.appendChild(el("span", "w1-badge is-unverifiable", "once"));
      meta.appendChild(el("strong", "", a.name));
      h.appendChild(meta);
      const actions = el("div", "w1-meta-row");
      if (a.status === "active") {
        const pBtn = el("button", "btn btn-ghost btn-xs", t("w1Pause"));
        pBtn.type = "button";
        pBtn.addEventListener("click", async function () {
          await apiFetch("/v1/automations/" + a.id + "/pause", { method: "POST", body: {} });
          await loadAutomationsView();
        });
        actions.appendChild(pBtn);
      } else if (a.status === "paused") {
        const rBtn = el("button", "btn btn-ghost btn-xs", t("w1Resume"));
        rBtn.type = "button";
        rBtn.addEventListener("click", async function () {
          await apiFetch("/v1/automations/" + a.id + "/resume", { method: "POST", body: {} });
          await loadAutomationsView();
        });
        actions.appendChild(rBtn);
      }
      const rmBtn = el("button", "btn btn-ghost btn-xs", t("w1Remove"));
      rmBtn.type = "button";
      rmBtn.addEventListener("click", async function () {
        await apiFetch("/v1/automations/" + a.id + "/remove", { method: "POST", body: {} });
        await loadAutomationsView();
      });
      actions.appendChild(rmBtn);
      h.appendChild(actions);
      card.appendChild(h);
      const details = [a.cron_expr, a.deadline_at ? ("by " + a.deadline_at) : null, a.precheck_cmd ? ("precheck: " + a.precheck_cmd) : null].filter(Boolean).join(" · ");
      if (details) card.appendChild(el("div", "w1-mono", details));
      card.appendChild(el("div", "w1-meta-row", a.prompt));
      dom.automationsContent.appendChild(card);
    }
  }

  const WAVE3_PROVIDERS = [
    "agy", "codex", "claude", "jeo", "gemini", "opencode", "pi", "grok",
    "cursor", "copilot", "kimi", "kiro", "goose", "hermes", "qwen-code",
    "cline", "droid", "devin", "openai", "anthropic", "openrouter",
    "deepseek", "ollama", "lmstudio", "llama-cpp", "vllm", "openai-compat", "router"
  ];

  function effectiveUiDryRun() {
    if (state.executor && state.executor.dry_run) return true;
    return Boolean(dom.dryRunCheckbox && dom.dryRunCheckbox.checked);
  }

  function makeW3ConfirmBtn(confirmKey, label, dangerFn) {
    const armed = state.w3ConfirmKey === confirmKey;
    const btn = el("button", "btn btn-ghost btn-xs" + (armed ? " is-danger" : ""), armed ? t("w3ConfirmAgain") : label);
    btn.type = "button";
    btn.setAttribute("data-confirm-key", confirmKey);
    btn.addEventListener("click", async function () {
      if (state.w3ConfirmKey !== confirmKey) {
        state.w3ConfirmKey = confirmKey;
        if (state.activeView === "plugins") renderPluginsView();
        else if (state.activeView === "tools") renderToolsSkillsView();
        return;
      }
      state.w3ConfirmKey = null;
      await dangerFn();
    });
    return btn;
  }

  async function loadSessionsView() {
    const res = await apiFetch("/api/ui/sessions");
    state.sessions = (res.ok && res.data && Array.isArray(res.data.sessions)) ? res.data.sessions : [];
    renderSessionsView();
  }

  function renderSessionsView() {
    if (!dom.sessionsContent) return;
    clearNode(dom.sessionsContent);
    if (dom.sessionsTotalPill) dom.sessionsTotalPill.textContent = String(state.sessions.length);
    if (dom.navSessionsBadge) {
      const act = state.sessions.filter(function (s) { return s.state === "active"; }).length;
      dom.navSessionsBadge.hidden = act === 0;
      dom.navSessionsBadge.textContent = String(act);
    }

    const dryNow = effectiveUiDryRun();
    const panel = el("div", "w1-panel");
    const head = el("div", "w1-panel-head");
    head.appendChild(el("h3", "w1-panel-title", t("navSessions")));
    head.appendChild(el("span", "w1-badge" + (dryNow ? " is-unverifiable" : " is-live"), dryNow ? t("w3DryRunActive") : t("w3LiveMode")));
    panel.appendChild(head);

    const form = el("form", "w1-form-row");
    const provSel = el("select", "text-input");
    for (let i = 0; i < WAVE3_PROVIDERS.length; i += 1) {
      const opt = el("option", "", WAVE3_PROVIDERS[i]);
      opt.value = WAVE3_PROVIDERS[i];
      provSel.appendChild(opt);
    }
    const promptInp = el("input", "text-input");
    promptInp.placeholder = t("w3PromptPlaceholder");
    const startBtn = el("button", "btn btn-primary btn-sm", t("w3StartSession"));
    startBtn.type = "submit";
    form.appendChild(provSel);
    form.appendChild(promptInp);
    form.appendChild(startBtn);
    form.addEventListener("submit", async function (e) {
      e.preventDefault();
      const res = await apiFetch("/api/ui/sessions/start", {
        method: "POST",
        body: {
          bot: state.selectedBot || "secretary",
          provider: provSel.value,
          prompt: promptInp.value.trim(),
          dry_run: effectiveUiDryRun()
        }
      });
      if (res.ok) {
        promptInp.value = "";
        showToast(t("w3Saved"), "ok");
        await loadSessionsView();
      } else {
        showToast(extractErrMsg(res.data, res.status), "error");
      }
    });
    panel.appendChild(form);
    dom.sessionsContent.appendChild(panel);

    if (state.sessions.length === 0) {
      dom.sessionsContent.appendChild(el("div", "empty-state", t("w3NoSessions")));
      return;
    }

    for (let i = 0; i < state.sessions.length; i += 1) {
      const s = state.sessions[i];
      const card = el("div", "w1-card");
      const h = el("div", "w1-card-head");
      const meta = el("div", "w1-meta-row");
      meta.appendChild(el("span", "w1-badge" + (s.state === "active" ? " is-live" : ""), s.state));
      meta.appendChild(el("span", "w1-badge", s.provider));
      meta.appendChild(el("strong", "", s.id));
      meta.appendChild(el("span", "w1-mono", "@" + s.bot_slug + " · " + String(s.turn_count) + " " + t("w3Turns")));
      h.appendChild(meta);

      const actions = el("div", "w1-meta-row");
      const forkBtn = el("button", "btn btn-ghost btn-xs", t("w3Fork"));
      forkBtn.type = "button";
      forkBtn.addEventListener("click", async function () {
        const r = await apiFetch("/api/ui/sessions/fork", {
          method: "POST",
          body: { session_id: s.id, dry_run: effectiveUiDryRun() }
        });
        if (!r.ok) {
          showToast(extractErrMsg(r.data, r.status), "error");
        } else {
          showToast(t("w3Saved"), "ok");
        }
        await loadSessionsView();
      });
      const compactBtn = el("button", "btn btn-ghost btn-xs", t("w3Compact"));
      compactBtn.type = "button";
      compactBtn.addEventListener("click", async function () {
        const r = await apiFetch("/api/ui/sessions/compact", { method: "POST", body: { session_id: s.id, keep: 2 } });
        if (!r.ok) {
          showToast(extractErrMsg(r.data, r.status), "error");
        } else {
          showToast(t("w3Saved"), "ok");
        }
        await loadSessionsView();
      });
      actions.appendChild(forkBtn);
      actions.appendChild(compactBtn);
      if (s.state === "stopped") {
        const resBtn = el("button", "btn btn-ghost btn-xs", t("w3Resume"));
        resBtn.type = "button";
        resBtn.addEventListener("click", async function () {
          const r = await apiFetch("/api/ui/sessions/resume", { method: "POST", body: { session_id: s.id } });
          if (!r.ok) {
            showToast(extractErrMsg(r.data, r.status), "error");
          } else {
            showToast(t("w3Saved"), "ok");
          }
          await loadSessionsView();
        });
        actions.appendChild(resBtn);
      } else {
        const stopBtn = el("button", "btn btn-ghost btn-xs", t("w3Stop"));
        stopBtn.type = "button";
        stopBtn.addEventListener("click", async function () {
          const r = await apiFetch("/api/ui/sessions/stop", { method: "POST", body: { session_id: s.id } });
          if (!r.ok) {
            showToast(extractErrMsg(r.data, r.status), "error");
          } else {
            showToast(t("w3Saved"), "ok");
          }
          await loadSessionsView();
        });
        actions.appendChild(stopBtn);
      }
      h.appendChild(actions);
      card.appendChild(h);
      if (s.native_session_id || s.parent_session_id) {
        const bits = [];
        if (s.native_session_id) bits.push("native=" + s.native_session_id);
        if (s.parent_session_id) bits.push("parent=" + s.parent_session_id);
        card.appendChild(el("div", "w1-mono", bits.join(" ")));
      }
      const sendForm = el("form", "w1-form-row");
      const inp = el("input", "text-input");
      inp.placeholder = t("w3PromptPlaceholder");
      const btn = el("button", "btn btn-ghost btn-xs", t("w3SendTurn"));
      btn.type = "submit";
      sendForm.appendChild(inp);
      sendForm.appendChild(btn);
      sendForm.addEventListener("submit", async function (e) {
        e.preventDefault();
        if (!inp.value.trim()) return;
        const r = await apiFetch("/api/ui/sessions/send", {
          method: "POST",
          body: { session_id: s.id, prompt: inp.value.trim(), dry_run: effectiveUiDryRun() }
        });
        if (r.ok) {
          inp.value = "";
          showToast(t("w3Saved"), "ok");
          await loadSessionsView();
        } else {
          showToast(extractErrMsg(r.data, r.status), "error");
        }
      });
      card.appendChild(sendForm);
      dom.sessionsContent.appendChild(card);
    }
  }

  async function loadPluginsView() {
    const [res, extRes] = await Promise.all([
      apiFetch("/api/ui/plugins"),
      apiFetch("/api/ui/plugins/extensions")
    ]);
    state.plugins = (res.ok && res.data && Array.isArray(res.data.plugins)) ? res.data.plugins : [];
    state.pluginExtensions = (extRes.ok && extRes.data) ? extRes.data : null;
    renderPluginsView();
  }

  function renderPluginsView() {
    if (!dom.pluginsContent) return;
    clearNode(dom.pluginsContent);
    if (dom.pluginsTotalPill) dom.pluginsTotalPill.textContent = String(state.plugins.length);
    if (dom.navPluginsBadge) {
      dom.navPluginsBadge.hidden = state.plugins.length === 0;
      dom.navPluginsBadge.textContent = String(state.plugins.length);
    }

    const headPanel = el("div", "w1-panel");
    const hp = el("div", "w1-panel-head");
    hp.appendChild(el("h3", "w1-panel-title", t("navPlugins")));
    const klBtn = el("button", "btn btn-ghost btn-xs", t("w3RefreshKilllist"));
    klBtn.type = "button";
    klBtn.addEventListener("click", async function () {
      const r = await apiFetch("/api/ui/plugins/killlist/refresh", { method: "POST", body: {} });
      showToast(r.ok ? t("w3Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
      await loadPluginsView();
    });
    hp.appendChild(klBtn);
    headPanel.appendChild(hp);
    dom.pluginsContent.appendChild(headPanel);

    if (state.plugins.length === 0) {
      dom.pluginsContent.appendChild(el("div", "empty-state", t("w3NoPlugins")));
    }
    for (let i = 0; i < state.plugins.length; i += 1) {
      const p = state.plugins[i];
      const card = el("div", "w1-card");
      const h = el("div", "w1-card-head");
      const meta = el("div", "w1-meta-row");
      meta.appendChild(el("span", "w1-badge" + (p.state === "enabled" || p.state === "active" ? " is-live" : ""), p.state));
      meta.appendChild(el("span", "w1-badge", p.execution_tier));
      meta.appendChild(el("strong", "", p.plugin_key + " v" + p.version));
      h.appendChild(meta);

      const actions = el("div", "w1-meta-row");
      if (p.state === "quarantined") {
        const rvBtn = el("button", "btn btn-ghost btn-xs", t("w3Reverify"));
        rvBtn.type = "button";
        rvBtn.addEventListener("click", async function () {
          const r = await apiFetch("/api/ui/plugins/reverify", { method: "POST", body: { plugin_key: p.plugin_key } });
          showToast(r.ok ? t("w3Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
          await loadPluginsView();
        });
        actions.appendChild(rvBtn);
      }
      if (p.state !== "revoked") {
        const isOn = p.state === "enabled" || p.state === "active";
        const toggleBtn = el("button", "btn btn-ghost btn-xs", isOn ? t("w3Disable") : t("w3Enable"));
        toggleBtn.type = "button";
        toggleBtn.addEventListener("click", async function () {
          const ep = isOn ? "/api/ui/plugins/disable" : "/api/ui/plugins/enable";
          const r = await apiFetch(ep, { method: "POST", body: { plugin_key: p.plugin_key } });
          showToast(r.ok ? t("w3Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
          await loadPluginsView();
        });
        actions.appendChild(toggleBtn);
        actions.appendChild(makeW3ConfirmBtn("plugin-revoke:" + p.plugin_key, t("w3Revoke"), async function () {
          const r = await apiFetch("/api/ui/plugins/revoke", { method: "POST", body: { plugin_key: p.plugin_key, reason: "ui" } });
          showToast(r.ok ? t("w3Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
          await loadPluginsView();
        }));
      }
      actions.appendChild(makeW3ConfirmBtn("plugin-remove:" + p.plugin_key, t("w3Remove"), async function () {
        const r = await apiFetch("/api/ui/plugins/remove", { method: "POST", body: { plugin_key: p.plugin_key } });
        showToast(r.ok ? t("w3Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
        await loadPluginsView();
      }));
      h.appendChild(actions);
      card.appendChild(h);
      card.appendChild(el("div", "w1-mono", "sha256=" + String(p.content_sha256 || "").slice(0, 16) + "…"));
      dom.pluginsContent.appendChild(card);
    }

    // M18 + H11: Surface all 6 extension points; render sidebarCards strictly inside <iframe sandbox="" srcdoc="...">
    const ext = state.pluginExtensions;
    const extPanel = el("div", "w1-panel");
    const eHead = el("div", "w1-panel-head");
    eHead.appendChild(el("h3", "w1-panel-title", t("w3ExtensionsTitle")));
    extPanel.appendChild(eHead);
    if (!ext) {
      extPanel.appendChild(el("div", "w1-meta-row", t("w3NoExtensions")));
    } else {
      const buckets = [
        ["agentHarnesses", ext.agent_harnesses || []],
        ["skills", ext.skills || []],
        ["taskSources", ext.task_sources || []],
        ["connections", ext.connections || []],
        ["jevPolicies", ext.jev_policies || []]
      ];
      let any = false;
      for (let b = 0; b < buckets.length; b += 1) {
        const list = buckets[b][1];
        if (list.length === 0) continue;
        any = true;
        extPanel.appendChild(el("div", "w1-mono", buckets[b][0] + ": " + String(list.length)));
        for (let j = 0; j < list.length; j += 1) {
          const item = list[j];
          const nm = (item.spec && (item.spec.name || item.spec.id)) ? String(item.spec.name || item.spec.id) : JSON.stringify(item.spec || {});
          extPanel.appendChild(el("div", "w1-meta-row", "[" + item.plugin_key + "] " + nm));
        }
      }
      const cards = Array.isArray(ext.sidebar_cards) ? ext.sidebar_cards : [];
      for (let c = 0; c < cards.length; c += 1) {
        any = true;
        const sc = cards[c];
        const wrap = el("div", "w1-card");
        wrap.appendChild(el("div", "w1-meta-row", "[" + sc.plugin_key + "] " + sc.title));
        const frame = el("iframe", "w3-plugin-frame");
        frame.setAttribute("sandbox", "");
        frame.setAttribute("title", sc.title);
        frame.setAttribute("srcdoc", sc.sanitized_html || "");
        wrap.appendChild(frame);
        extPanel.appendChild(wrap);
      }
      if (!any) {
        extPanel.appendChild(el("div", "w1-meta-row", t("w3NoExtensions")));
      }
    }
    dom.pluginsContent.appendChild(extPanel);
  }

  async function loadToolsSkillsView() {
    const botQ = state.selectedBot ? ("?bot=" + encodeURIComponent(state.selectedBot)) : "";
    const [tRes, sRes] = await Promise.all([
      apiFetch("/api/ui/bot-tools" + botQ),
      apiFetch("/api/ui/skills/standalone" + botQ)
    ]);
    state.botTools = (tRes.ok && tRes.data && Array.isArray(tRes.data.tools)) ? tRes.data.tools : [];
    state.standaloneSkills = (sRes.ok && sRes.data && Array.isArray(sRes.data.skills)) ? sRes.data.skills : [];
    renderToolsSkillsView();
  }

  function renderToolsSkillsView() {
    if (!dom.toolsContent) return;
    clearNode(dom.toolsContent);
    const total = state.botTools.length + state.standaloneSkills.length;
    if (dom.toolsTotalPill) dom.toolsTotalPill.textContent = String(total);
    if (dom.navToolsBadge) {
      dom.navToolsBadge.hidden = total === 0;
      dom.navToolsBadge.textContent = String(total);
    }

    // Per-bot multi-provider selector panel
    const provPanel = el("div", "w1-panel");
    const pHead = el("div", "w1-panel-head");
    pHead.appendChild(el("h3", "w1-panel-title", t("w3ProviderTitle") + " (@" + (state.selectedBot || "secretary") + ")"));
    provPanel.appendChild(pHead);
    const pForm = el("form", "w1-form-row");
    const pSel = el("select", "text-input");
    for (let i = 0; i < WAVE3_PROVIDERS.length; i += 1) {
      const o = el("option", "", WAVE3_PROVIDERS[i]);
      o.value = WAVE3_PROVIDERS[i];
      pSel.appendChild(o);
    }
    const mInp = el("input", "text-input");
    mInp.placeholder = t("w3ModelPlaceholder");
    const pBtn = el("button", "btn btn-primary btn-sm", t("w3SetProviderBtn"));
    pBtn.type = "submit";
    pForm.appendChild(pSel);
    pForm.appendChild(mInp);
    pForm.appendChild(pBtn);
    pForm.addEventListener("submit", async function (e) {
      e.preventDefault();
      const res = await apiFetch("/api/ui/bots/set-provider", {
        method: "POST",
        body: {
          bot: state.selectedBot || "secretary",
          provider: pSel.value,
          model: mInp.value.trim()
        }
      });
      if (res.ok) {
        showToast(t("w3Saved"), "ok");
      } else {
        showToast(extractErrMsg(res.data, res.status), "error");
      }
    });
    provPanel.appendChild(pForm);
    dom.toolsContent.appendChild(provPanel);

    // Bot MCP tools panel
    const toolPanel = el("div", "w1-panel");
    const tHead = el("div", "w1-panel-head");
    tHead.appendChild(el("h3", "w1-panel-title", t("w3BotToolsTitle")));
    toolPanel.appendChild(tHead);
    const tForm = el("form", "w1-form-row");
    const nameInp = el("input", "text-input");
    nameInp.placeholder = t("w3ToolNamePlaceholder");
    const urlInp = el("input", "text-input");
    urlInp.placeholder = t("w3ToolUrlPlaceholder");
    const addBtn = el("button", "btn btn-ghost btn-sm", t("w3AddToolBtn"));
    addBtn.type = "submit";
    tForm.appendChild(nameInp);
    tForm.appendChild(urlInp);
    tForm.appendChild(addBtn);
    tForm.addEventListener("submit", async function (e) {
      e.preventDefault();
      if (!nameInp.value.trim() || !urlInp.value.trim()) return;
      const r = await apiFetch("/api/ui/bot-tools/add", {
        method: "POST",
        body: {
          bot: state.selectedBot || "secretary",
          server_name: nameInp.value.trim(),
          url: urlInp.value.trim()
        }
      });
      if (r.ok) {
        nameInp.value = "";
        urlInp.value = "";
        showToast(t("w3Saved"), "ok");
        await loadToolsSkillsView();
      } else {
        showToast(extractErrMsg(r.data, r.status), "error");
      }
    });
    toolPanel.appendChild(tForm);
    if (state.botTools.length === 0) {
      toolPanel.appendChild(el("div", "w1-meta-row", t("w3NoTools")));
    } else {
      for (let i = 0; i < state.botTools.length; i += 1) {
        const bt = state.botTools[i];
        const card = el("div", "w1-card");
        const ch = el("div", "w1-card-head");
        const cm = el("div", "w1-meta-row");
        cm.appendChild(el("span", "w1-badge", bt.transport));
        cm.appendChild(el("strong", "", bt.server_name));
        cm.appendChild(el("span", "w1-mono", "gen=" + String(bt.revocation_generation)));
        ch.appendChild(cm);
        const ca = el("div", "w1-meta-row");
        ca.appendChild(makeW3ConfirmBtn("tool-revoke:" + bt.bot_slug + ":" + bt.server_name, t("w3Revoke"), async function () {
          const r = await apiFetch("/api/ui/bot-tools/revoke", { method: "POST", body: { bot: bt.bot_slug, server_name: bt.server_name } });
          showToast(r.ok ? t("w3Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
          await loadToolsSkillsView();
        }));
        ca.appendChild(makeW3ConfirmBtn("tool-rm:" + bt.bot_slug + ":" + bt.server_name, t("w3Remove"), async function () {
          const r = await apiFetch("/api/ui/bot-tools/rm", { method: "POST", body: { bot: bt.bot_slug, server_name: bt.server_name } });
          showToast(r.ok ? t("w3Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
          await loadToolsSkillsView();
        }));
        ch.appendChild(ca);
        card.appendChild(ch);
        toolPanel.appendChild(card);
      }
    }
    dom.toolsContent.appendChild(toolPanel);

    // Standalone skills panel
    const skPanel = el("div", "w1-panel");
    const sHead = el("div", "w1-panel-head");
    sHead.appendChild(el("h3", "w1-panel-title", t("w3SkillsTitle")));
    const sBtns = el("div", "w1-meta-row");
    const syncBtn = el("button", "btn btn-ghost btn-xs", t("w3SyncDryRunBtn"));
    syncBtn.type = "button";
    syncBtn.addEventListener("click", async function () {
      const r = await apiFetch("/api/ui/skills/sync", { method: "POST", body: { targets: ["agents", "claude"], mode: "symlink", dry_run: true } });
      showToast(r.ok ? ("dry-run: " + String((r.data.synced || []).length)) : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
    });
    const unsyncBtn = makeW3ConfirmBtn("skills-unsync", t("w3UnsyncBtn"), async function () {
      const r = await apiFetch("/api/ui/skills/unsync", { method: "POST", body: {} });
      showToast(r.ok ? t("w3Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
      await loadToolsSkillsView();
    });
    sBtns.appendChild(syncBtn);
    sBtns.appendChild(unsyncBtn);
    sHead.appendChild(sBtns);
    skPanel.appendChild(sHead);
    if (state.standaloneSkills.length === 0) {
      skPanel.appendChild(el("div", "w1-meta-row", t("w3NoSkills")));
    } else {
      for (let i = 0; i < state.standaloneSkills.length; i += 1) {
        const sk = state.standaloneSkills[i];
        const card = el("div", "w1-card");
        const cm = el("div", "w1-meta-row");
        cm.appendChild(el("span", "w1-badge is-live", sk.source));
        cm.appendChild(el("strong", "", sk.name));
        cm.appendChild(el("span", "w1-mono", "toon=" + String(sk.toon_bytes) + "B"));
        card.appendChild(cm);
        if (sk.description) card.appendChild(el("div", "w1-meta-row", sk.description));
        skPanel.appendChild(card);
      }
    }
    dom.toolsContent.appendChild(skPanel);
  }

  // ---- Wave 4: Inline Visuals, Connectors, Webhooks, Suggestions & Memory/Chats ----
  function buildThemedVisualSrcdoc(sanitizedHtml) {
    const cs = getComputedStyle(document.documentElement);
    const isLight = state.theme === "light";
    const bg = cs.getPropertyValue("--bg-surface-solid").trim() || cs.getPropertyValue("--bg").trim() || (isLight ? "#ffffff" : "#0b0f19");
    const pageBg = cs.getPropertyValue("--bg").trim() || (isLight ? "#f6f8fc" : "#090d14");
    const text = cs.getPropertyValue("--text").trim() || (isLight ? "#0f172a" : "#e2e8f0");
    const border = cs.getPropertyValue("--border").trim() || (isLight ? "#d9e2ef" : "#334155");
    const accent = cs.getPropertyValue("--accent").trim() || (isLight ? "#0369a1" : "#6366f1");
    const themeCss = "<style data-jeo-theme-bridge>:root{--background:" + pageBg + ";--card:" + bg + ";--foreground:" + text + ";--border:" + border + ";--accent:" + accent + ";--primary:" + accent + ";--jeo-bg:" + bg + ";--jeo-text:" + text + ";--jeo-border:" + border + ";--jeo-accent:" + accent + ";}body{margin:0;padding:12px;background:var(--card);color:var(--foreground);font-family:system-ui,sans-serif;}</style>";
    const html = safeStr(sanitizedHtml || "");
    const headClose = html.toLowerCase().indexOf("</head>");
    if (headClose >= 0) {
      return html.slice(0, headClose) + themeCss + html.slice(headClose);
    }
    return html + themeCss;
  }

  function createSandboxedVisualCard(vis) {
    const card = el("div", "w4-visual-card");
    const head = el("div", "w4-visual-head");
    head.appendChild(el("strong", "", safeStr(vis.title || vis.file)));
    head.appendChild(el("span", "w4-badge-enforced", t("w4InlineVisualLabel") + " · sandbox=\"\""));
    card.appendChild(head);
    const frame = document.createElement("iframe");
    frame.className = "w4-visual-frame";
    frame.setAttribute("sandbox", "");
    frame.setAttribute("title", safeStr(vis.title || vis.file || "visual"));
    frame.dataset.rawSrcdoc = safeStr(vis.srcdoc || "");
    frame.setAttribute("srcdoc", buildThemedVisualSrcdoc(vis.srcdoc));
    card.appendChild(frame);
    return card;
  }

  function mountInlineVisualsForBubble(container, task) {
    const raw = safeStr(task.result_text || "");
    const key = String(task.id) + ":" + String(raw.length);
    const cached = state.inlineVisualCache.get(key);
    if (Array.isArray(cached)) {
      for (let i = 0; i < cached.length && i < 8; i += 1) {
        container.appendChild(createSandboxedVisualCard(cached[i]));
      }
      return;
    }
    const slot = el("div", "w4-visual-slot");
    container.appendChild(slot);
    apiFetch("/api/ui/visuals/render", {
      method: "POST",
      body: { bot_slug: task.bot_slug || state.selectedBot || "secretary", text: raw }
    }).then(function (r) {
      if (!r.ok || !r.data || !Array.isArray(r.data.visuals)) return;
      state.inlineVisualCache.set(key, r.data.visuals);
      clearNode(slot);
      for (let i = 0; i < r.data.visuals.length && i < 8; i += 1) {
        slot.appendChild(createSandboxedVisualCard(r.data.visuals[i]));
      }
    });
  }

  async function loadConnectorsView() {
    const r = await apiFetch("/api/ui/connectors");
    state.connectors = (r.ok && r.data && Array.isArray(r.data.bindings)) ? r.data.bindings : [];
    state.connectorStatus = (r.ok && r.data) ? r.data.status : null;
    if (dom.connectorsTotalPill) dom.connectorsTotalPill.textContent = String(state.connectors.length);
    if (dom.navConnectorsBadge) {
      dom.navConnectorsBadge.hidden = state.connectors.length === 0;
      dom.navConnectorsBadge.textContent = String(state.connectors.length);
    }
    renderConnectorsView();
  }

  function renderConnectorsView() {
    if (!dom.connectorsContent) return;
    clearNode(dom.connectorsContent);
    if (state.connectorStatus && state.connectorStatus.security_model) {
      const sec = state.connectorStatus.security_model;
      const banner = el("div", "w4-security-banner");
      const enf = el("div", "");
      enf.appendChild(el("span", "w4-badge-enforced", t("w4SecurityEnforced")));
      for (let i = 0; i < (sec.enforced || []).length; i += 1) {
        enf.appendChild(el("div", "w1-meta-row", "• " + sec.enforced[i]));
      }
      const prm = el("div", "");
      prm.appendChild(el("span", "w4-badge-prompt", t("w4SecurityPrompt")));
      for (let i = 0; i < (sec.prompt_instructed || []).length; i += 1) {
        prm.appendChild(el("div", "w1-meta-row", "• " + sec.prompt_instructed[i]));
      }
      banner.appendChild(enf);
      banner.appendChild(prm);
      dom.connectorsContent.appendChild(banner);
    }

    const panel = el("div", "w1-panel");
    const head = el("div", "w1-panel-head");
    head.appendChild(el("h3", "w1-panel-title", t("navConnectors")));
    const syncBtn = el("button", "btn btn-ghost btn-xs", t("w4SyncSkills"));
    syncBtn.type = "button";
    syncBtn.addEventListener("click", async function () {
      const r = await apiFetch("/api/ui/connectors/sync-skills", { method: "POST", body: {} });
      showToast(r.ok ? t("w4Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
      await loadConnectorsView();
    });
    head.appendChild(syncBtn);
    panel.appendChild(head);

    const form = el("div", "w4-form-grid");
    const kindSel = el("select", "select-input");
    ["github", "slack", "discord", "telegram", "linear", "google", "webhook"].forEach(function (k) {
      const o = document.createElement("option");
      o.value = k;
      o.textContent = k;
      kindSel.appendChild(o);
    });
    const wsIn = el("input", "text-input");
    wsIn.type = "text";
    wsIn.placeholder = "org/repo or workspace-id";
    const addBtn = el("button", "btn btn-primary btn-xs", t("w4AddConnector"));
    addBtn.type = "button";
    addBtn.addEventListener("click", async function () {
      const slug = state.selectedBot || (state.bots[0] && state.bots[0].slug) || "secretary";
      const ws = wsIn.value.trim();
      if (!ws) return;
      const r = await apiFetch("/api/ui/connectors/add", {
        method: "POST",
        body: { bot_slug: slug, kind: kindSel.value, workspace_id: ws }
      });
      showToast(r.ok ? t("w4Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
      if (r.ok) wsIn.value = "";
      await loadConnectorsView();
    });
    form.appendChild(kindSel);
    form.appendChild(wsIn);
    form.appendChild(addBtn);
    panel.appendChild(form);

    if (state.connectors.length === 0) {
      panel.appendChild(el("div", "w1-meta-row", t("w4NoConnectors")));
    } else {
      for (let i = 0; i < state.connectors.length; i += 1) {
        const b = state.connectors[i];
        const card = el("div", "w1-card");
        const row = el("div", "w1-meta-row");
        row.appendChild(el("span", "w1-badge is-live", b.kind));
        row.appendChild(el("strong", "", "@" + b.bot_slug + " / " + b.workspace_id));
        row.appendChild(el("span", "w1-mono", t("w4SkillBound") + ": connector-" + b.kind));
        const testBtn = el("button", "btn btn-ghost btn-xs", t("w4Test"));
        testBtn.type = "button";
        testBtn.addEventListener("click", async function () {
          const r = await apiFetch("/api/ui/connectors/test", {
            method: "POST",
            body: { bot_slug: b.bot_slug, kind: b.kind, workspace_id: b.workspace_id, dry_run: true }
          });
          showToast(r.ok ? "OK (dry-run)" : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
        });
        const rmBtn = el("button", "btn btn-ghost btn-xs is-danger", t("w4Remove"));
        rmBtn.type = "button";
        rmBtn.addEventListener("click", async function () {
          const r = await apiFetch("/api/ui/connectors/remove", {
            method: "POST",
            body: { bot_slug: b.bot_slug, kind: b.kind, workspace_id: b.workspace_id }
          });
          showToast(r.ok ? t("w4Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
          await loadConnectorsView();
        });
        row.appendChild(testBtn);
        row.appendChild(rmBtn);
        card.appendChild(row);
        panel.appendChild(card);
      }
    }
    dom.connectorsContent.appendChild(panel);
  }

  async function loadWebhooksView() {
    const hRes = await apiFetch("/api/ui/webhooks");
    const cRes = await apiFetch("/api/ui/webhooks/calls");
    state.webhooks = (hRes.ok && hRes.data && Array.isArray(hRes.data.hooks)) ? hRes.data.hooks : [];
    state.webhookCalls = (cRes.ok && cRes.data && Array.isArray(cRes.data.calls)) ? cRes.data.calls : [];
    if (dom.webhooksTotalPill) dom.webhooksTotalPill.textContent = String(state.webhooks.length);
    if (dom.navWebhooksBadge) {
      dom.navWebhooksBadge.hidden = state.webhooks.length === 0;
      dom.navWebhooksBadge.textContent = String(state.webhooks.length);
    }
    renderWebhooksView();
  }

  function renderWebhooksView() {
    if (!dom.webhooksContent) return;
    clearNode(dom.webhooksContent);
    const panel = el("div", "w1-panel");
    const head = el("div", "w1-panel-head");
    head.appendChild(el("h3", "w1-panel-title", t("navWebhooks")));
    head.appendChild(el("span", "w4-badge-enforced", t("w4WebhookNotice")));
    panel.appendChild(head);

    const form = el("div", "w4-form-grid");
    const nameIn = el("input", "text-input");
    nameIn.type = "text";
    nameIn.placeholder = "ci-hook";
    const adapterSel = el("select", "select-input");
    ["standard", "github", "sentry", "linear", "pagerduty", "stripe"].forEach(function (a) {
      const o = document.createElement("option");
      o.value = a;
      o.textContent = a;
      adapterSel.appendChild(o);
    });
    const addBtn = el("button", "btn btn-primary btn-xs", t("w4CreateWebhook"));
    addBtn.type = "button";
    addBtn.addEventListener("click", async function () {
      const slug = state.selectedBot || (state.bots[0] && state.bots[0].slug) || "secretary";
      const nm = nameIn.value.trim();
      if (!nm) return;
      const r = await apiFetch("/api/ui/webhooks/create", {
        method: "POST",
        body: { bot_slug: slug, name: nm, adapter: adapterSel.value }
      });
      showToast(r.ok ? t("w4Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
      if (r.ok) nameIn.value = "";
      await loadWebhooksView();
    });
    form.appendChild(nameIn);
    form.appendChild(adapterSel);
    form.appendChild(addBtn);
    panel.appendChild(form);

    if (state.webhooks.length === 0) {
      panel.appendChild(el("div", "w1-meta-row", t("w4NoWebhooks")));
    } else {
      for (let i = 0; i < state.webhooks.length; i += 1) {
        const h = state.webhooks[i];
        const card = el("div", "w1-card");
        const row = el("div", "w1-meta-row");
        row.appendChild(el("span", "w1-badge is-live", h.adapter));
        row.appendChild(el("strong", "", h.hook_id + " (" + h.name + ")"));
        row.appendChild(el("span", "w1-mono", "state=" + h.state + " rev=" + h.rev + " epoch=" + h.epoch + " gen=" + h.key_generation));
        const toggleBtn = el("button", "btn btn-ghost btn-xs", h.state === "paused" ? t("w4Resume") : t("w4Pause"));
        toggleBtn.type = "button";
        toggleBtn.addEventListener("click", async function () {
          const ep = h.state === "paused" ? "/api/ui/webhooks/resume" : "/api/ui/webhooks/pause";
          await apiFetch(ep, { method: "POST", body: { hook_id: h.hook_id } });
          await loadWebhooksView();
        });
        const revealBtn = el("button", "btn btn-ghost btn-xs", t("w4RevealOnce"));
        revealBtn.type = "button";
        revealBtn.addEventListener("click", async function () {
          const r = await apiFetch("/api/ui/webhooks/" + encodeURIComponent(h.hook_id) + "/reveal", { method: "POST", body: {} });
          if (!r.ok || !r.data) {
            showToast(extractErrMsg(r.data, r.status), "error");
            return;
          }
          const existingRev = card.querySelector(".w4-reveal-box");
          if (existingRev) existingRev.remove();
          const revBox = el("div", "w1-meta-row w4-reveal-box");
          revBox.appendChild(el("span", "w4-badge-enforced", t("w4RevealDone")));
          revBox.appendChild(el("span", "w1-mono", safeStr(r.data.ingress_path || "") + " · " + safeStr(r.data.secret || "")));
          card.appendChild(revBox);
        });
        const rotBtn = el("button", "btn btn-ghost btn-xs", t("w4Rotate"));
        rotBtn.type = "button";
        rotBtn.addEventListener("click", async function () {
          await apiFetch("/api/ui/webhooks/rotate", { method: "POST", body: { hook_id: h.hook_id, grace_secs: 3600 } });
          await loadWebhooksView();
        });
        const delBtn = el("button", "btn btn-ghost btn-xs is-danger", t("w4Delete"));
        delBtn.type = "button";
        delBtn.addEventListener("click", async function () {
          await apiFetch("/api/ui/webhooks/delete", { method: "POST", body: { hook_id: h.hook_id } });
          await loadWebhooksView();
        });
        row.appendChild(toggleBtn);
        row.appendChild(revealBtn);
        row.appendChild(rotBtn);
        row.appendChild(delBtn);
        card.appendChild(row);
        panel.appendChild(card);
      }
    }
    dom.webhooksContent.appendChild(panel);

    const callsPanel = el("div", "w1-panel");
    callsPanel.appendChild(el("h3", "w1-panel-title", t("w4CallsTitle")));
    if (state.webhookCalls.length === 0) {
      callsPanel.appendChild(el("div", "w1-meta-row", t("w4NoCalls")));
    } else {
      for (let i = 0; i < state.webhookCalls.length; i += 1) {
        const c = state.webhookCalls[i];
        const card = el("div", "w1-card");
        card.appendChild(el("div", "w1-meta-row", c.call_id + " · " + c.hook_id + " · " + c.state + " · epoch=" + c.epoch));
        callsPanel.appendChild(card);
      }
    }
    dom.webhooksContent.appendChild(callsPanel);
  }

  async function loadSuggestionsView() {
    const slug = state.selectedBot || (state.bots[0] && state.bots[0].slug) || "secretary";
    const laRes = await apiFetch("/api/ui/look-around?bot=" + encodeURIComponent(slug));
    const sRes = await apiFetch("/api/ui/suggestions?all=1");
    state.lookAround = (laRes.ok && laRes.data) ? laRes.data.config : null;
    state.suggestions = (sRes.ok && sRes.data && Array.isArray(sRes.data.suggestions)) ? sRes.data.suggestions : [];
    if (dom.suggestionsTotalPill) dom.suggestionsTotalPill.textContent = String(state.suggestions.length);
    if (dom.navSuggestionsBadge) {
      dom.navSuggestionsBadge.hidden = state.suggestions.length === 0;
      dom.navSuggestionsBadge.textContent = String(state.suggestions.length);
    }
    renderSuggestionsView();
  }

  function renderSuggestionsView() {
    if (!dom.suggestionsContent) return;
    clearNode(dom.suggestionsContent);
    const slug = state.selectedBot || (state.bots[0] && state.bots[0].slug) || "secretary";
    const laPanel = el("div", "w1-panel");
    const lHead = el("div", "w1-panel-head");
    lHead.appendChild(el("h3", "w1-panel-title", t("w4LookAroundTitle")));
    const runBtn = el("button", "btn btn-primary btn-xs", t("w4RunLookAround"));
    runBtn.type = "button";
    runBtn.addEventListener("click", async function () {
      const r = await apiFetch("/api/ui/look-around/run", { method: "POST", body: { bot_slug: slug, dry_run: true } });
      showToast(r.ok ? t("w4Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
      await loadSuggestionsView();
    });
    lHead.appendChild(runBtn);
    laPanel.appendChild(lHead);
    if (state.lookAround) {
      laPanel.appendChild(el("div", "w1-meta-row", "every=" + state.lookAround.every + " weekdays_only=" + String(state.lookAround.weekdays_only) + " · " + t("w4FocusLabel") + ": " + safeStr(state.lookAround.focus || "-")));
    }
    dom.suggestionsContent.appendChild(laPanel);

    const sPanel = el("div", "w1-panel");
    sPanel.appendChild(el("h3", "w1-panel-title", t("w4SuggestionsTitle")));
    if (state.suggestions.length === 0) {
      sPanel.appendChild(el("div", "w1-meta-row", t("w4NoSuggestions")));
    } else {
      for (let i = 0; i < state.suggestions.length; i += 1) {
        const s = state.suggestions[i];
        const card = el("div", "w1-card");
        const row = el("div", "w1-meta-row");
        row.appendChild(el("span", "w1-badge is-live", s.status));
        row.appendChild(el("strong", "", safeStr(s.title)));
        const accBtn = el("button", "btn btn-ghost btn-xs", t("w4Accept"));
        accBtn.type = "button";
        accBtn.addEventListener("click", async function () {
          await apiFetch("/api/ui/suggestions/accept", { method: "POST", body: { id: s.id } });
          await loadSuggestionsView();
        });
        const disBtn = el("button", "btn btn-ghost btn-xs", t("w4Dismiss"));
        disBtn.type = "button";
        disBtn.addEventListener("click", async function () {
          await apiFetch("/api/ui/suggestions/dismiss", { method: "POST", body: { id: s.id } });
          await loadSuggestionsView();
        });
        row.appendChild(accBtn);
        row.appendChild(disBtn);
        card.appendChild(row);
        card.appendChild(el("div", "w1-meta-row", safeStr(s.why)));
        sPanel.appendChild(card);
      }
    }
    dom.suggestionsContent.appendChild(sPanel);
  }

  async function loadMemoryChatsView() {
    const slug = state.selectedBot || (state.bots[0] && state.bots[0].slug) || "secretary";
    const [hRes, jRes, cRes, vRes, cfgRes] = await Promise.all([
      apiFetch("/api/ui/memory/history?bot=" + encodeURIComponent(slug)),
      apiFetch("/api/ui/memory/journal?bot=" + encodeURIComponent(slug)),
      apiFetch("/api/ui/chats?all=1"),
      apiFetch("/api/ui/visuals?bot=" + encodeURIComponent(slug)),
      apiFetch("/api/ui/memory/tidy-up-config?bot=" + encodeURIComponent(slug))
    ]);
    state.memoryHistory = (hRes.ok && hRes.data && Array.isArray(hRes.data.history)) ? hRes.data.history : [];
    state.memoryJournal = (jRes.ok && jRes.data) ? safeStr(jRes.data.journal || "") : "";
    state.homeChats = (cRes.ok && cRes.data && Array.isArray(cRes.data.chats)) ? cRes.data.chats : [];
    state.inlineVisuals = (vRes.ok && vRes.data && Array.isArray(vRes.data.files)) ? vRes.data.files : [];
    state.memoryTidyCadence = (cfgRes.ok && cfgRes.data && cfgRes.data.cadence) ? safeStr(cfgRes.data.cadence) : "night";
    const total = state.homeChats.length + state.memoryHistory.length;
    if (dom.memoryTotalPill) dom.memoryTotalPill.textContent = String(total);
    if (dom.navMemoryBadge) {
      dom.navMemoryBadge.hidden = total === 0;
      dom.navMemoryBadge.textContent = String(total);
    }
    renderMemoryChatsView();
  }

  function renderMemoryChatsView() {
    if (!dom.memoryContent) return;
    clearNode(dom.memoryContent);
    const slug = state.selectedBot || (state.bots[0] && state.bots[0].slug) || "secretary";

    const cPanel = el("div", "w1-panel");
    const cHead = el("div", "w1-panel-head");
    cHead.appendChild(el("h3", "w1-panel-title", t("w4ChatsTitle")));
    const newBtn = el("button", "btn btn-primary btn-xs", t("w4NewChat"));
    newBtn.type = "button";
    newBtn.addEventListener("click", async function () {
      const r = await apiFetch("/api/ui/chats/new", { method: "POST", body: { bot_slug: slug, person: "owner", actor: "owner" } });
      showToast(r.ok ? t("w4Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
      await loadMemoryChatsView();
    });
    cHead.appendChild(newBtn);
    cPanel.appendChild(cHead);
    if (state.homeChats.length === 0) {
      cPanel.appendChild(el("div", "w1-meta-row", t("w4NoChats")));
    } else {
      for (let i = 0; i < state.homeChats.length; i += 1) {
        const ch = state.homeChats[i];
        const card = el("div", "w1-card");
        card.appendChild(el("div", "w1-meta-row", ch.id + " · @" + ch.bot_slug + " · person=" + ch.person_id + " · " + safeStr(ch.title)));
        cPanel.appendChild(card);
      }
    }
    dom.memoryContent.appendChild(cPanel);

    const tPanel = el("div", "w1-panel");
    const tHead = el("div", "w1-panel-head");
    tHead.appendChild(el("h3", "w1-panel-title", t("w4TidyUpTitle")));
    const tidyBtn = el("button", "btn btn-ghost btn-xs", t("w4TidyUpDryRun"));
    tidyBtn.type = "button";
    tidyBtn.addEventListener("click", async function () {
      const r = await apiFetch("/api/ui/memory/tidy-up", { method: "POST", body: { bot_slug: slug, dry_run: true } });
      showToast(r.ok ? ("reply-only: " + String(r.data.initial_lines) + " -> " + String(r.data.final_lines)) : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
    });
    tHead.appendChild(tidyBtn);
    tPanel.appendChild(tHead);
    const cadRow = el("div", "w1-meta-row");
    const cadLabel = el("label", "field-label", t("w4TidyCadenceLabel"));
    cadLabel.setAttribute("for", "w4-tidy-cadence-select");
    const cadSel = document.createElement("select");
    cadSel.id = "w4-tidy-cadence-select";
    cadSel.className = "input input-sm";
    const cadOpts = [
      { value: "night", label: t("w4TidyCadenceDaily") },
      { value: "week", label: t("w4TidyCadenceWeekly") },
      { value: "off", label: t("w4TidyCadenceOff") }
    ];
    for (let i = 0; i < cadOpts.length; i += 1) {
      const opt = document.createElement("option");
      opt.value = cadOpts[i].value;
      opt.textContent = cadOpts[i].label;
      if (state.memoryTidyCadence === cadOpts[i].value) opt.selected = true;
      cadSel.appendChild(opt);
    }
    cadSel.addEventListener("change", async function () {
      const next = cadSel.value;
      const r = await apiFetch("/api/ui/memory/tidy-up-config", {
        method: "POST",
        body: { bot_slug: slug, cadence: next }
      });
      if (r.ok && r.data && r.data.cadence) {
        state.memoryTidyCadence = safeStr(r.data.cadence);
        showToast(t("w4Saved"), "ok");
      } else {
        cadSel.value = state.memoryTidyCadence;
        showToast(extractErrMsg(r.data, r.status), "error");
      }
    });
    cadRow.appendChild(cadLabel);
    cadRow.appendChild(cadSel);
    tPanel.appendChild(cadRow);
    tPanel.appendChild(el("h4", "w1-panel-title", t("w4HistoryTitle")));
    if (state.memoryHistory.length === 0) {
      tPanel.appendChild(el("div", "w1-meta-row", t("w4NoHistory")));
    } else {
      for (let i = 0; i < state.memoryHistory.length; i += 1) {
        const mh = state.memoryHistory[i];
        const card = el("div", "w1-card");
        const row = el("div", "w1-meta-row");
        row.appendChild(el("span", "w1-badge is-live", mh.op));
        row.appendChild(el("span", "", safeStr(mh.fact_text)));
        const uBtn = el("button", "btn btn-ghost btn-xs", mh.undoable ? t("w4Undo") : t("w4RedactedNoUndo"));
        uBtn.type = "button";
        uBtn.disabled = !mh.undoable || Boolean(mh.undone_at);
        uBtn.addEventListener("click", async function () {
          const r = await apiFetch("/api/ui/memory/undo", { method: "POST", body: { bot_slug: slug, id: mh.id } });
          showToast(r.ok ? t("w4Saved") : extractErrMsg(r.data, r.status), r.ok ? "ok" : "error");
          await loadMemoryChatsView();
        });
        row.appendChild(uBtn);
        card.appendChild(row);
        tPanel.appendChild(card);
      }
    }
    tPanel.appendChild(el("h4", "w1-panel-title", t("w4JournalTitle")));
    tPanel.appendChild(el("pre", "w4-journal-pre", state.memoryJournal || "-"));
    dom.memoryContent.appendChild(tPanel);

    const vPanel = el("div", "w1-panel");
    vPanel.appendChild(el("h3", "w1-panel-title", t("w4VisualsTitle")));
    if (state.inlineVisuals.length === 0) {
      vPanel.appendChild(el("div", "w1-meta-row", t("w4NoVisuals")));
    } else {
      for (let i = 0; i < state.inlineVisuals.length; i += 1) {
        const file = state.inlineVisuals[i];
        const row = el("div", "w1-meta-row");
        row.appendChild(el("span", "w1-mono", file));
        const pBtn = el("button", "btn btn-ghost btn-xs", t("w4Preview"));
        pBtn.type = "button";
        pBtn.addEventListener("click", async function () {
          const r = await apiFetch("/api/ui/visuals/render", { method: "POST", body: { bot_slug: slug, file: file } });
          if (r.ok && r.data && Array.isArray(r.data.visuals) && r.data.visuals[0]) {
            state.inlineVisualPreview = r.data.visuals[0];
            renderMemoryChatsView();
          }
        });
        row.appendChild(pBtn);
        vPanel.appendChild(row);
      }
    }
    if (state.inlineVisualPreview) {
      vPanel.appendChild(createSandboxedVisualCard(state.inlineVisualPreview));
    }
    dom.memoryContent.appendChild(vPanel);
  }

  mountStaticIcons();
  initTheme();
  initLang();
  bindEvents();
  bootstrapSession();
})();
