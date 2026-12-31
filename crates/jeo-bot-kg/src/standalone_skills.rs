//! Standalone Orca-independent skills registry and opt-in managed fan-out.
//!
//! - Canonical store: `$JEO_BOT_HOME/skills/<name>/` (+ optional project `.agents/skills/<name>/`)
//! - Preserves `SKILL.toon` (`<= 1536 B` Tier-1 stub), `SKILL.md`, and 10-state `skill_lifecycle_fsm` status
//! - Bundled native `jeo-bot` skills: `git-worktree`, `orchestration`, `items`, `mcp-tools`, `sessions`
//! - Opt-in managed fan-out (`sync --targets ... --mode symlink|copy [--dry-run] [--force]` / `unsync`)
//!   tracked in `fanout-manifest.json` with per-file SHA-256 digests, symlink targets,
//!   incremental persistence, user-edit protection, symlink backup/restore, and preserved dir perms.

use crate::skills::validate_skill_name;
use crate::{KgDb, KgError};
use jeo_bot_policy::{sha256_hex, SKILL_TOON_MAX_BYTES};
use jeo_bot_store::{ensure_private_dir, now_iso, write_private_file, BotHome};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

pub const FANOUT_MANIFEST_FILENAME: &str = "fanout-manifest.json";
pub const FANOUT_BACKUP_DIRNAME: &str = ".fanout-backups";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundledStandaloneSkill {
    pub name: &'static str,
    pub description: &'static str,
    pub toon: &'static str,
    pub skill_md: &'static str,
    pub reference_cli_md: &'static str,
}

pub const BUNDLED_STANDALONE_SKILLS: [BundledStandaloneSkill; 5] = [
    BundledStandaloneSkill {
        name: "git-worktree",
        description: "Manage isolated git worktrees via jeo-bot worktree CLI",
        toon: "N:git-worktree\nD:Manage isolated git worktrees via jeo-bot worktree create, list, ps, rm, and prune.\nG:git worktree isolation branch setup\nU[3]:worktree-create,worktree-list,worktree-cleanup\nR[1]:references/cli.md\n",
        skill_md: "# git-worktree\n\nUse `jeo-bot worktree` to create, inspect, and clean up isolated Git worktrees.\n\n## Core Workflow\n1. Create a child worktree: `jeo-bot worktree create <name> --repo <dir> --placement new-child --json`\n2. Inspect active worktrees and dirty state: `jeo-bot worktree list --json`\n3. Remove finished worktrees safely: `jeo-bot worktree rm <id|name> [--delete-branch] --json`\n4. Reconcile stale metadata: `jeo-bot worktree prune --json`\n\nLoad `references/cli.md` via `jeo-bot skills get git-worktree --reference references/cli.md` for full flags.\n",
        reference_cli_md: "# git-worktree CLI Reference\n\n- `jeo-bot worktree create <name> [--repo <dir>] [--branch <b>] [--base-branch <ref>] [--placement new-child|new-top-level] [--setup skip|run] [--bot <slug>] [--json]`\n- `jeo-bot worktree list [--repo <dir>] [--json]`\n- `jeo-bot worktree ps [--repo <dir>] [--json]`\n- `jeo-bot worktree rm <id|name> [--force] [--delete-branch] [--archive-hook skip|run] [--json]`\n- `jeo-bot worktree prune [--repo <dir>] [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "orchestration",
        description: "Coordinate runs, tasks, supervised workers, and agent mail via jeo-bot orch",
        toon: "N:orchestration\nD:Coordinate runs, tasks, supervised workers, persistent sessions, and priority agent mail via jeo-bot orch.\nG:orchestration workers mail runs tasks\nU[3]:worker-dispatch,agent-mail,liveness-check\nR[1]:references/cli.md\n",
        skill_md: "# orchestration\n\nUse `jeo-bot orch` to run structured multi-agent workflows with POSIX PGID worker supervision and priority agent mail.\n\n## Core Workflow\n1. Check runtime status: `jeo-bot orch status --json`\n2. Create a run: `jeo-bot orch run create --objective \"<goal>\" --json`\n3. Start a worker (optionally inside a persistent session): `jeo-bot orch worker-start --cmd \"<cmd>\" [--session <session_id>] --json`\n4. Send mail directly to a bot, `@all`, `@idle`, `@worktree:<id>`, or `session:<id>`.\n5. Inspect 3-verdict liveness (`live`, `exited`, `unverifiable`) before retrying or stopping.\n\nLoad `references/cli.md` via `jeo-bot skills get orchestration --reference references/cli.md`.\n",
        reference_cli_md: "# orchestration CLI Reference\n\n- `jeo-bot orch status [--json]`\n- `jeo-bot orch run create --objective <text> [--bot <slug>] [--json]`\n- `jeo-bot orch worker-start --cmd <shell-cmd> [--run <id>] [--task <id>] [--session <session_id>] [--worktree <sel>] [--item <id>] [--wait] [--json]`\n- `jeo-bot orch worker-list [--run <id>] [--json]`\n- `jeo-bot orch worker-status <dispatch_id> [--json]`\n- `jeo-bot orch worker-stop <dispatch_id> [--json]`\n- `jeo-bot orch send --to <addr|session:<id>> --subject <subj> --body <body> [--priority normal|high|urgent] [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "items",
        description: "Track planned/working/waiting/needs-you work items and decision cards",
        toon: "N:items\nD:Track work items, optimistic version locks, waiting check-backs, and multi-question needs-you decision cards via jeo-bot item.\nG:items inbox decisions waiting close-guard\nU[3]:item-create,decision-card,close-guard\nR[1]:references/cli.md\n",
        skill_md: "# items\n\nUse `jeo-bot item` to manage work items across `planned`, `working`, `waiting`, `needs_you`, `done`, and `canceled`.\n\n## Core Workflow\n1. Create an item: `jeo-bot item add \"<title>\" --bot <slug> --json`\n2. Add a comment: `jeo-bot item comment <id> \"<message>\" --json`\n3. Ask owner decisions: `jeo-bot item set <id> --status needs-you --ask \"Deploy?\" --option \"Yes\" --option \"No\" --recommended 1 --expected-version <v>`\n4. Answer questions: `jeo-bot item answer <id> --question <qid> --option 1`\n5. Close safely (blocked when active workers, pending waits, or open PRs remain unless `--force --reason`).\n\nLoad `references/cli.md` via `jeo-bot skills get items --reference references/cli.md`.\n",
        reference_cli_md: "# items CLI Reference\n\n- `jeo-bot item add <title> [--bot <slug>] [--status planned|working] [--description <d>] [--done-means <m>] [--assignee <a>] [--json]`\n- `jeo-bot item list [--bot <slug>] [--status <s>] [--limit <n>] [--json]`\n- `jeo-bot item show <id> [--json]`\n- `jeo-bot item set <id> [--status <s>] [--expected-version <n>] [--ask <q?> --option <o> --recommended <1-based>] [--comment <c>] [--waiting-note <w>] [--json]`\n- `jeo-bot item comment <id> <message> [--actor <a>] [--json]`\n- `jeo-bot item answer <id> [--question <qid>] [--option <1-based>] [--text <reply>] [--actor <a>] [--json]`\n- `jeo-bot item done <id> [--expected-version <n>] [--force --reason <r>] [--json]`\n- `jeo-bot item cancel <id> [--expected-version <n>] [--force --reason <r>] [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "mcp-tools",
        description: "Serve jeo-bot MCP tools and manage dynamic per-bot MCP connections with secret relay",
        toon: "N:mcp-tools\nD:Run jeo-bot MCP server over stdio or loopback HTTP and manage dynamic per-bot MCP tools with keychain OAuth secret relay.\nG:mcp tools server relay keychain\nU[3]:mcp-serve,bot-tools,secret-relay\nR[1]:references/cli.md\n",
        skill_md: "# mcp-tools\n\nUse `jeo-bot mcp serve` to expose `jeo-bot` state safely to external agents, and `jeo-bot bot tools` to manage per-bot MCP tool servers with SHA-256 schema pinning and origin-bound secret relay.\n\n## Core Workflow\n1. Serve over stdio: `jeo-bot mcp serve --stdio`\n2. Serve read-only loopback HTTP: `jeo-bot mcp serve --http 127.0.0.1:7890 --token-env MCP_TOKEN`\n3. Register a tool server: `jeo-bot bot tools add <name> --bot <slug> --url <https://...> --json`\n4. Connect and pin tool schemas: `jeo-bot bot tools connect <name> --bot <slug> [--json]`\n5. Revoke relay tokens immediately: `jeo-bot bot tools revoke <name> --bot <slug> --json`\n\nLoad `references/cli.md` via `jeo-bot skills get mcp-tools --reference references/cli.md`.\n",
        reference_cli_md: "# mcp-tools CLI Reference\n\n- `jeo-bot mcp serve --stdio [--allow-writes]`\n- `jeo-bot mcp serve --http 127.0.0.1:<port> (--token <tok> | --token-env <VAR>) [--allow-writes]`\n- `jeo-bot bot tools list [--bot <slug>] [--json]`\n- `jeo-bot bot tools add <name> --bot <slug> (--url <url> | --cmd <cmd> [--arg <a>]) [--json]`\n- `jeo-bot bot tools connect <name> --bot <slug> [--secret-env <VAR>] [--repin] [--json]`\n- `jeo-bot bot tools rm <name> --bot <slug> [--json]`\n- `jeo-bot bot tools revoke <name> --bot <slug> [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "sessions",
        description: "Run persistent multi-turn provider sessions with resume, fork, and compact",
        toon: "N:sessions\nD:Manage persistent stateful multi-turn provider sessions across CLI, ACP, and API/local providers with fork and pinned-invariant compaction.\nG:sessions multi-turn resume fork compact\nU[3]:session-start,session-send,session-compact\nR[1]:references/cli.md\n",
        skill_md: "# sessions\n\nUse `jeo-bot session` to run continuous multi-turn conversations inside the same persistent session bound to a bot, provider, model, account, and worktree.\n\n## Core Workflow\n1. Target a bot at any provider: `jeo-bot bot set-provider <bot> --provider <p> [--model <m>] [--account <a>]`\n2. Start a session: `jeo-bot session start --bot <slug> [--provider <p>] [--worktree <path>] --json`\n3. Continue multi-turn work in the same session: `jeo-bot session send <session_id> --prompt \"<msg>\" --json`\n4. Fork or compact safely: `jeo-bot session fork <session_id>` / `jeo-bot session compact <session_id> --keep 4`\n5. Stop cleanly: `jeo-bot session stop <session_id>`\n\nLoad `references/cli.md` via `jeo-bot skills get sessions --reference references/cli.md`.\n",
        reference_cli_md: "# sessions CLI Reference\n\n- `jeo-bot session list [--bot <slug>] [--state active|paused|compacted|stopped] [--json]`\n- `jeo-bot session start --bot <slug> [--provider <p>] [--model <m>] [--account <a>] [--worktree <path>] [--prompt <text> | --prompt-file <path>] [--json]`\n- `jeo-bot session send <session_id> (--prompt <text> | --prompt-file <path>) [--pinned] [--dry-run] [--json]`\n- `jeo-bot session show <session_id> [--json]`\n- `jeo-bot session resume <session_id> [--json]`\n- `jeo-bot session fork <session_id> [--prompt <text>] [--json]`\n- `jeo-bot session compact <session_id> [--keep <n>] [--json]`\n- `jeo-bot session stop <session_id> [--json]`\n",
    },
];

/// Standalone operational skills auto-bound when a connector is enabled (Req A).
/// Zero Orca references; valid `jeo-bot` CLI examples only; every `SKILL.toon` <= 1536 B.
pub const BUNDLED_CONNECTOR_SKILLS: [BundledStandaloneSkill; 9] = [
    BundledStandaloneSkill {
        name: "connector-github",
        description: "Operate standalone GitHub connector (21 events, own-event loop guard, bot-reply identity split)",
        toon: "N:connector-github\nD:Operate standalone GitHub connector via jeo-bot connector and bot reply with 21 canonical events and own-event loop guard.\nG:github connector pr ci review reply\nU[3]:github-events,bot-reply,attribution\nR[1]:references/cli.md\n",
        skill_md: "# connector-github\n\nOperate GitHub inside `jeo-bot` standalone.\n\n## Core Workflow\n- Inspect bindings: `jeo-bot connector list --kind github --json`\n- Reply in waking issue/PR thread as bot: `jeo-bot bot reply --bot <slug> --source github --external-id <id> --message \"<text>\"`\n- Outside the waking thread, include `asked by <name> via <Bot>` when asked by a non-owner.\n- Supports all 21 canonical events; `pr_opened` is the sole human `fromOwner` exception.\n",
        reference_cli_md: "# connector-github CLI Reference\n\n- `jeo-bot connector add --bot <slug> --kind github --workspace <owner/repo> [--token-env GITHUB_TOKEN] [--json]`\n- `jeo-bot connector list --kind github [--json]`\n- `jeo-bot connector test --bot <slug> --kind github --workspace <owner/repo> [--dry-run] [--json]`\n- `jeo-bot bot reply --bot <slug> --source github --external-id <thread_id> --message <text> [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "connector-slack",
        description: "Operate standalone Slack connector with structured cards, outbox delivery, and thread muting",
        toon: "N:connector-slack\nD:Operate standalone Slack connector via jeo-bot slack post, bot reply --card-file, and deterministic leave-thread muting.\nG:slack connector cards threads outbox\nU[3]:slack-post,slack-cards,leave-thread\nR[1]:references/cli.md\n",
        skill_md: "# connector-slack\n\nSlack always speaks as the bot (`asked by ...` is never appended on Slack).\n\n## Core Workflow\n- Post message: `jeo-bot slack post --channel <name> --bot <slug> --message \"<text>\" [--dry-run] [--json]`\n- Post structured card (immediate only; `--at` rejected): `jeo-bot slack post --channel <name> --bot <slug> --card-file card.json --json`\n- Reply in thread: `jeo-bot bot reply --bot <slug> --source slack --external-id <ch:ts> --card-file card.json`\n- Leave thread (authoritative server journal): `jeo-bot bot leave-thread --bot <slug> --source slack --external-id <ch:ts>`\n",
        reference_cli_md: "# connector-slack CLI Reference\n\n- `jeo-bot connector add --bot <slug> --kind slack --workspace <team_id> [--token-env SLACK_BOT_TOKEN] [--json]`\n- `jeo-bot slack post --channel <name> --bot <slug> --message <text> [--at <ts>] [--dry-run] [--json]`\n- `jeo-bot slack post --channel <name> --bot <slug> --card-file <path> [--dry-run] [--json]`\n- `jeo-bot bot reply --bot <slug> --source slack --external-id <ch:ts> --message <text> [--json]`\n- `jeo-bot bot leave-thread --bot <slug> --source slack --external-id <ch:ts> [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "connector-discord",
        description: "Operate standalone Discord connector with 7-server cap, role allowlist, and persistent thread links",
        toon: "N:connector-discord\nD:Operate standalone Discord connector via jeo-bot connector and bot reply with 7-server cap and role-based Who can ask gating.\nG:discord connector servers roles reply\nU[3]:discord-links,who-can-ask,leave-thread\nR[1]:references/cli.md\n",
        skill_md: "# connector-discord\n\nDiscord enforces a max of 7 servers per bot (DM uses 1 slot) and role-ID allowlisting.\n\n## Core Workflow\n- Bind server: `jeo-bot connector add --bot <slug> --kind discord --workspace <guild_id> --roles <role_id> --json`\n- Reply in thread: `jeo-bot bot reply --bot <slug> --source discord --external-id <thread_id> --message \"<text>\"`\n- Leave thread when server journal allows: `jeo-bot bot leave-thread --bot <slug> --source discord --external-id <thread_id>`\n",
        reference_cli_md: "# connector-discord CLI Reference\n\n- `jeo-bot connector add --bot <slug> --kind discord --workspace <guild_id> [--roles <r1,r2>] [--token-env DISCORD_BOT_TOKEN] [--json]`\n- `jeo-bot connector list --kind discord [--json]`\n- `jeo-bot bot reply --bot <slug> --source discord --external-id <thread_id> --message <text> [--json]`\n- `jeo-bot bot leave-thread --bot <slug> --source discord --external-id <thread_id> [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "connector-telegram",
        description: "Operate standalone Telegram Bot API connector with group privacy control and 6-turn bot loop cap",
        toon: "N:connector-telegram\nD:Operate standalone Telegram Bot API connector via jeo-bot telegram updates, send, and privacy with 6-turn bot-to-bot cap.\nG:telegram connector botapi privacy cap\nU[3]:telegram-updates,telegram-send,group-privacy\nR[1]:references/cli.md\n",
        skill_md: "# connector-telegram\n\nTelegram runs host-locally via Bot API with consecutive bot-to-bot turn cap `<= 6`.\n\n## Core Workflow\n- Poll updates: `jeo-bot telegram updates [--token-env TELEGRAM_BOT_TOKEN] [--dry-run] [--json]`\n- Send message: `jeo-bot telegram send --bot <slug> --chat-id <id> --text \"<msg>\" [--dry-run] [--json]`\n- Group privacy: `jeo-bot telegram privacy --read-all [--dry-run] [--json]`\n",
        reference_cli_md: "# connector-telegram CLI Reference\n\n- `jeo-bot connector add --bot <slug> --kind telegram --workspace <bot_id> [--token-env TELEGRAM_BOT_TOKEN] [--json]`\n- `jeo-bot telegram updates [--token-env TELEGRAM_BOT_TOKEN] [--dry-run] [--json]`\n- `jeo-bot telegram send --bot <slug> --chat-id <id> --text <msg> [--from-bot] [--dry-run] [--json]`\n- `jeo-bot telegram privacy --read-all [--dry-run] [--json]`\n- `jeo-bot telegram privacy --no-read-all [--dry-run] [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "connector-linear",
        description: "Operate standalone Linear GraphQL connector with writeId safety and cross-user attribution",
        toon: "N:connector-linear\nD:Operate standalone Linear GraphQL connector via jeo-bot linear with assigned/mentioned/issue_created/issue_moved events and writeId safety.\nG:linear graphql connector issues comments\nU[3]:linear-issue,linear-comment,linear-create\nR[1]:references/cli.md\n",
        skill_md: "# connector-linear\n\nLinear commands auto-append `asked by <name> via <Bot>` for non-owner requests and surface `writeId` when writes are unconfirmed.\n\n## Core Workflow\n- Read issue: `jeo-bot linear issue --id ENG-1 [--dry-run] [--json]`\n- Search issues: `jeo-bot linear search --query \"bug\" [--dry-run] [--json]`\n- Add comment: `jeo-bot linear comment --bot <slug> --id ENG-1 --body \"<text>\" [--requester <name>] --json`\n- Set status / create: `jeo-bot linear status --id ENG-1 --status <stateId>` / `jeo-bot linear create --title \"<t>\" --team <teamId>`\n",
        reference_cli_md: "# connector-linear CLI Reference\n\n- `jeo-bot linear issue --id <id> [--dry-run] [--json]`\n- `jeo-bot linear search --query <query> [--dry-run] [--json]`\n- `jeo-bot linear list-issues [--dry-run] [--json]`\n- `jeo-bot linear comment --id <id> --body <text> [--bot <slug>] [--requester <name>] [--non-owner] [--write-id <wid>] [--dry-run] [--json]`\n- `jeo-bot linear status --id <id> --status <stateId> [--dry-run] [--json]`\n- `jeo-bot linear create --title <t> [--team <teamId>] [--dry-run] [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "connector-google",
        description: "Operate standalone Google Workspace connector (owner OAuth, off per bot until enabled, draft-first)",
        toon: "N:connector-google\nD:Operate standalone Google Workspace connector via jeo-bot google draft, event, and trigger-check (off per bot until enabled).\nG:google gmail calendar drive docs oauth\nU[3]:gmail-draft,calendar-event,trigger-match\nR[1]:references/cli.md\n",
        skill_md: "# connector-google\n\nGoogle Workspace uses host-local owner OAuth and stays disabled per bot until explicitly enabled. Always draft-first.\n\n## Core Workflow\n- Create Gmail draft: `jeo-bot google draft --bot <slug> --to <addr> --subject <s> --body <b> [--requester <name>] [--dry-run] [--json]`\n- Create Calendar event: `jeo-bot google event --bot <slug> --title <t> --description <d> [--requester <name>] [--dry-run] [--json]`\n- Test trigger matcher: `jeo-bot google trigger-check --subject <s> [--account <a>] [--labels l1,l2] [--minutes-until <n>] [--dry-run] [--json]`\n",
        reference_cli_md: "# connector-google CLI Reference\n\n- `jeo-bot connector add --bot <slug> --kind google --workspace <account> --google-enabled [--json]`\n- `jeo-bot google draft --bot <slug> --to <addr> --subject <s> --body <b> [--requester <name>] [--non-owner] [--dry-run] [--json]`\n- `jeo-bot google event --bot <slug> --title <t> [--description <d>] [--requester <name>] [--non-owner] [--dry-run] [--json]`\n- `jeo-bot google drive-desc --bot <slug> --name <n> [--description <d>] [--requester <name>] [--non-owner] [--dry-run] [--json]`\n- `jeo-bot google trigger-check [--filter-json <json>] [--kind gmail.new_email] [--subject <s>] [--account <a>] [--labels <l>] [--minutes-until <n>] [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "connector-canva",
        description: "Operate standalone Canva connector preset (Connect API or remote MCP via privsep)",
        toon: "N:connector-canva\nD:Operate standalone Canva connector preset via jeo-bot connector canva and privsep with vault-only credentials.\nG:canva design connector mcp privsep\nU[2]:canva-setup,canva-designs\nR[1]:references/cli.md\n",
        skill_md: "# connector-canva\n\nConfigure Canva via Connect API or official remote MCP (`https://mcp.canva.com/mcp`). Credentials live strictly in the encrypted vault.\n\n## Core Workflow\n- Inspect offer card: `jeo-bot connectors offer canva --json`\n- Configure via vault: `jeo-bot connector canva --key-env CANVA_API_KEY --mode mcp --json`\n",
        reference_cli_md: "# connector-canva CLI Reference\n\n- `jeo-bot connectors offer canva [--workspace <name>] [--json]`\n- `jeo-bot connector canva --key-env <VAR> [--mode api|mcp] [--scopes <csv>] [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "connector-composio",
        description: "Operate standalone Composio app broker with shared trigger routing and vault-only API key",
        toon: "N:connector-composio\nD:Operate standalone Composio app broker via jeo-bot composio setup, connect, tools, and events.\nG:composio broker triggers webhook connector\nU[3]:composio-setup,composio-connect,composio-events\nR[1]:references/cli.md\n",
        skill_md: "# connector-composio\n\nManage third-party app integrations through a host-only Composio API key stored in the encrypted vault.\n\n## Core Workflow\n- Setup key & shared webhook: `jeo-bot composio setup --key-env COMPOSIO_API_KEY --json`\n- Connect an app for a bot: `jeo-bot composio connect --app <slug> --bot <slug> --user-id <uid> --trigger <SLUG> --json`\n- List tools: `jeo-bot composio tools [--app <slug>] --json`\n",
        reference_cli_md: "# connector-composio CLI Reference\n\n- `jeo-bot composio setup [--key-env <VAR>] [--json]`\n- `jeo-bot composio connect --app <slug> [--bot <slug>] [--user-id <id>] [--trigger <SLUG>] [--json]`\n- `jeo-bot composio tools [--app <slug>] [--json]`\n- `jeo-bot composio events [--hook <id>] [--trigger <SLUG>] [--user-id <id>] [--json]`\n",
    },
    BundledStandaloneSkill {
        name: "connector-webhook",
        description: "Operate standalone signed webhooks (6 HMAC adapters, shared rule matcher, epoch fencing)",
        toon: "N:connector-webhook\nD:Operate standalone signed webhooks via jeo-bot webhooks list, create, check, rotate, pause, resume, reveal, and calls (no secrets printed by default).\nG:webhook hmac signature matcher epoch\nU[3]:webhook-create,webhook-check,webhook-rotate\nR[1]:references/cli.md\n",
        skill_md: "# connector-webhook\n\nNormal CLI commands never print webhook URLs or secret keys (use one-time `reveal` or `$JEO_BOT_HOME/webhook-secrets.json`).\n\n## Core Workflow\n- List hooks: `jeo-bot webhooks list [--bot <slug>] [--json]`\n- Test rule matcher: `jeo-bot webhooks check --rule '<spec>' --payload-json '<json>' --json`\n- Rotate secret with grace window or immediate stop: `jeo-bot webhooks rotate <hook_id> [--stop-now] --json`\n- Reveal secret once: `jeo-bot webhooks reveal <hook_id> --json`\n- Inspect ledger calls: `jeo-bot webhooks calls [--hook <hook_id>] --json`\n",
        reference_cli_md: "# connector-webhook CLI Reference\n\n- `jeo-bot webhooks list [--bot <slug>] [--json]`\n- `jeo-bot webhooks create --bot <slug> --name <n> --adapter standard [--rule <spec>] [--hourly-cap <n>] [--secret-env <VAR>] [--json]`\n- `jeo-bot webhooks check --rule <spec> --payload-json <json> [--headers-json <json>] [--json]`\n- `jeo-bot webhooks rotate <hook_id> [--grace-secs <n>] [--stop-now] [--secret-env <VAR>] [--json]`\n- `jeo-bot webhooks reveal <hook_id> [--json]`\n- `jeo-bot webhooks pause <hook_id> [--json]`\n- `jeo-bot webhooks resume <hook_id> [--json]`\n- `jeo-bot webhooks delete <hook_id> [--json]`\n- `jeo-bot webhooks calls [--hook <hook_id>] [--limit <n>] [--json]`\n",
    },
];

pub fn connector_skill_name(kind: &str) -> Option<&'static str> {
    let k = kind.trim().to_ascii_lowercase();
    match k.as_str() {
        "github" | "gh" => Some("connector-github"),
        "slack" => Some("connector-slack"),
        "discord" => Some("connector-discord"),
        "telegram" | "tg" => Some("connector-telegram"),
        "linear" => Some("connector-linear"),
        "google" | "workspace" | "google-workspace" => Some("connector-google"),
        "canva" => Some("connector-canva"),
        "composio" => Some("connector-composio"),
        "webhook" | "webhooks" => Some("connector-webhook"),
        _ => None,
    }
}

fn find_bundled_connector_skill(name: &str) -> Option<&'static BundledStandaloneSkill> {
    BUNDLED_CONNECTOR_SKILLS.iter().find(|s| s.name == name)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ManagedConnectorMarker {
    kind: String,
    hashes: BTreeMap<String, String>,
}

fn managed_connector_hashes(skill: &BundledStandaloneSkill) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    m.insert("SKILL.toon".to_string(), sha256_hex(skill.toon.as_bytes()));
    m.insert(
        "SKILL.md".to_string(),
        sha256_hex(skill.skill_md.as_bytes()),
    );
    m.insert(
        "references/cli.md".to_string(),
        sha256_hex(skill.reference_cli_md.as_bytes()),
    );
    m
}

/// Automatically surfaces and binds a standalone connector skill into `$JEO_BOT_HOME/skills/`.
/// H12: Never overwrites an existing user-written skill directory lacking `.managed-connector`.
/// L-N6: Records per-file SHA-256 hashes inside `.managed-connector` so user edits survive unbind.
pub fn bind_connector_skill(home: &BotHome, kind: &str) -> Result<String, KgError> {
    let skill_name = connector_skill_name(kind).ok_or_else(|| {
        KgError::InvalidArg(format!("unknown connector kind '{kind}' for skill binding"))
    })?;
    let skill = find_bundled_connector_skill(skill_name)
        .ok_or_else(|| KgError::NotFound(format!("bundled skill '{skill_name}' missing")))?;
    if skill.toon.len() > SKILL_TOON_MAX_BYTES as usize {
        return Err(KgError::PolicyRejected(format!(
            "connector skill '{skill_name}' SKILL.toon exceeds {SKILL_TOON_MAX_BYTES} bytes"
        )));
    }
    let root = home.skills_dir();
    let sdir = root.join(skill.name);
    if sdir.exists() && !sdir.join(".managed-connector").exists() {
        // Preserve user-written skill verbatim; do not overwrite or stamp `.managed-connector`.
        return Ok(skill.name.to_string());
    }
    ensure_private_dir(&root)?;
    let refs = sdir.join("references");
    ensure_private_dir(&refs)?;
    write_private_file(&sdir.join("SKILL.toon"), skill.toon.as_bytes())?;
    write_private_file(&sdir.join("SKILL.md"), skill.skill_md.as_bytes())?;
    write_private_file(&refs.join("cli.md"), skill.reference_cli_md.as_bytes())?;
    let marker = ManagedConnectorMarker {
        kind: kind.trim().to_string(),
        hashes: managed_connector_hashes(skill),
    };
    let marker_bytes = serde_json::to_vec_pretty(&marker)
        .map_err(|e| KgError::InvalidArg(format!("failed to serialize marker: {e}")))?;
    write_private_file(&sdir.join(".managed-connector"), &marker_bytes)?;
    Ok(skill.name.to_string())
}

/// Read-only inspection of `$JEO_BOT_HOME/skills/connector-*` (zero disk writes — H12).
pub fn inspect_connector_skills(
    home: &BotHome,
    active_kinds: &[String],
) -> ConnectorSkillSyncReport {
    let mut active_set = std::collections::BTreeSet::new();
    for k in active_kinds {
        if let Some(sn) = connector_skill_name(k) {
            active_set.insert(sn.to_string());
        }
    }
    let mut report = ConnectorSkillSyncReport::default();
    for skill in &BUNDLED_CONNECTOR_SKILLS {
        let sdir = home.skills_dir().join(skill.name);
        if active_set.contains(skill.name) && sdir.exists() {
            report.active.push(skill.name.to_string());
        }
    }
    report
}

/// Unbinds a managed standalone connector skill from `$JEO_BOT_HOME/skills/`.
/// L-N6: Verifies recorded SHA-256 digests; if the user edited any managed file or added
/// extra files, removes ONLY `.managed-connector` and preserves the directory verbatim.
pub fn unbind_connector_skill(home: &BotHome, kind: &str) -> Result<bool, KgError> {
    let Some(skill_name) = connector_skill_name(kind) else {
        return Ok(false);
    };
    let sdir = home.skills_dir().join(skill_name);
    if !sdir.exists() {
        return Ok(false);
    }
    let marker_path = sdir.join(".managed-connector");
    if !marker_path.exists() {
        return Ok(false);
    }
    let marker_raw = fs::read_to_string(&marker_path).unwrap_or_default();
    let expected_hashes = serde_json::from_str::<ManagedConnectorMarker>(&marker_raw)
        .ok()
        .map(|m| m.hashes)
        .or_else(|| find_bundled_connector_skill(skill_name).map(managed_connector_hashes))
        .unwrap_or_default();

    let mut modified_by_user = false;
    for (rel, want_sha) in &expected_hashes {
        let p = sdir.join(rel);
        match fs::read(&p) {
            Ok(bytes) => {
                if sha256_hex(&bytes) != *want_sha {
                    modified_by_user = true;
                    break;
                }
            }
            Err(_) => {
                modified_by_user = true;
                break;
            }
        }
    }
    if !modified_by_user {
        // Also preserve if the user added extra files inside the skill root or references/.
        for entry in fs::read_dir(&sdir)?.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name != ".managed-connector"
                && name != "references"
                && !expected_hashes.contains_key(&name)
            {
                modified_by_user = true;
                break;
            }
        }
        let refs = sdir.join("references");
        if !modified_by_user && refs.is_dir() {
            for entry in fs::read_dir(&refs)?.flatten() {
                let rel = format!("references/{}", entry.file_name().to_string_lossy());
                if !expected_hashes.contains_key(&rel) {
                    modified_by_user = true;
                    break;
                }
            }
        }
    }
    if modified_by_user {
        // Release managed ownership marker without deleting the user's edited skill.
        let _ = fs::remove_file(&marker_path);
        return Ok(false);
    }
    fs::remove_dir_all(&sdir)?;
    Ok(true)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorSkillSyncReport {
    pub bound: Vec<String>,
    pub unbound: Vec<String>,
    pub active: Vec<String>,
}

/// Reconciles `$JEO_BOT_HOME/skills/connector-*` strictly against `active_kinds`.
pub fn sync_connector_skills(
    home: &BotHome,
    active_kinds: &[String],
) -> Result<ConnectorSkillSyncReport, KgError> {
    let mut active_set = std::collections::BTreeSet::new();
    for k in active_kinds {
        if let Some(sn) = connector_skill_name(k) {
            active_set.insert(sn.to_string());
        }
    }
    let mut report = ConnectorSkillSyncReport::default();
    for skill in &BUNDLED_CONNECTOR_SKILLS {
        let sdir = home.skills_dir().join(skill.name);
        if active_set.contains(skill.name) {
            let existed = sdir.exists();
            let bound = bind_connector_skill(home, skill.name.trim_start_matches("connector-"))?;
            if !existed {
                report.bound.push(bound.clone());
            }
            report.active.push(bound);
        } else if unbind_connector_skill(home, skill.name.trim_start_matches("connector-"))? {
            report.unbound.push(skill.name.to_string());
        }
    }
    Ok(report)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FanoutMode {
    Symlink,
    Copy,
}

impl FanoutMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Symlink => "symlink",
            Self::Copy => "copy",
        }
    }
}

impl std::str::FromStr for FanoutMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "symlink" | "link" => Ok(Self::Symlink),
            "copy" => Ok(Self::Copy),
            other => Err(format!(
                "invalid fanout mode '{other}' (expected: symlink, copy)"
            )),
        }
    }
}

/// Supported managed fan-out target agent directories (relative to `$HOME` or project root).
pub fn resolve_fanout_target_rel_dir(target: &str) -> Result<&'static str, KgError> {
    match target.trim().to_ascii_lowercase().as_str() {
        "agents" => Ok(".agents/skills"),
        "claude" => Ok(".claude/skills"),
        "codex" => Ok(".codex/skills"),
        "agy" | "antigravity" => Ok(".gemini/config/skills"),
        "cursor" => Ok(".cursor/skills"),
        "gemini" => Ok(".gemini/skills"),
        "opencode" => Ok(".opencode/skills"),
        "pi" => Ok(".pi/agent/skills"),
        "jeo" => Ok(".jeo/skills"),
        other => Err(KgError::InvalidArg(format!(
            "unsupported fanout target '{other}' (supported: agents, claude, codex, agy, cursor, gemini, opencode, pi, jeo)"
        ))),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandaloneSkillSummary {
    pub name: String,
    pub description: String,
    pub source: String,
    pub has_toon: bool,
    pub has_skill_md: bool,
    pub toon_bytes: usize,
    pub lifecycle_state: Option<String>,
    pub references: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StandaloneSkillDetail {
    pub name: String,
    pub source: String,
    pub reference: Option<String>,
    pub content: String,
    pub toon: Option<String>,
    pub sha256: String,
    pub lifecycle_state: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanoutPlacement {
    pub skill_name: String,
    pub target: String,
    pub mode: FanoutMode,
    pub dest_path: String,
    pub source_path: String,
    pub backup_path: Option<String>,
    #[serde(default)]
    pub backup_symlink_target: Option<String>,
    #[serde(default)]
    pub file_digests: BTreeMap<String, String>,
    #[serde(default)]
    pub symlink_target: Option<String>,
    pub placed_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanoutManifest {
    pub version: u32,
    #[serde(default)]
    pub placements: Vec<FanoutPlacement>,
    pub updated_at: String,
}

impl Default for FanoutManifest {
    fn default() -> Self {
        Self {
            version: 1,
            placements: Vec::new(),
            updated_at: now_iso(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct FanoutSyncOptions {
    pub targets: Vec<String>,
    pub mode: FanoutMode,
    pub dry_run: bool,
    pub force: bool,
    pub target_root: Option<PathBuf>,
    pub project_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanoutSyncReport {
    pub dry_run: bool,
    pub mode: String,
    pub targets: Vec<String>,
    pub synced: Vec<String>,
    pub skipped_unmanaged: Vec<String>,
    pub backed_up: Vec<String>,
    pub manifest_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FanoutUnsyncReport {
    pub removed: Vec<String>,
    pub restored: Vec<String>,
    pub skipped_missing: Vec<String>,
    #[serde(default)]
    pub skipped_modified: Vec<String>,
}

fn is_lifecycle_state_allowed(state: Option<&str>) -> bool {
    match state {
        None => true,
        Some(s) => matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "active" | "approved" | "verified"
        ),
    }
}

/// Ensures target directory exists WITHOUT modifying permissions of pre-existing user dirs (L8).
fn ensure_dir_preserve_perms(dir: &Path) -> Result<(), KgError> {
    if !dir.exists() {
        fs::create_dir_all(dir)?;
    }
    Ok(())
}

/// Materializes the 5 bundled standalone `jeo-bot` skills into `$JEO_BOT_HOME/skills/`
/// without overwriting any existing user-edited skill directories.
pub fn ensure_bundled_standalone_skills(home: &BotHome) -> Result<Vec<String>, KgError> {
    let root = home.skills_dir();
    ensure_private_dir(&root)?;
    let mut created = Vec::new();
    for skill in &BUNDLED_STANDALONE_SKILLS {
        if skill.toon.len() > SKILL_TOON_MAX_BYTES as usize {
            return Err(KgError::PolicyRejected(format!(
                "bundled skill '{}' SKILL.toon exceeds {SKILL_TOON_MAX_BYTES} bytes",
                skill.name
            )));
        }
        let sdir = root.join(skill.name);
        if sdir.exists() {
            continue;
        }
        let refs = sdir.join("references");
        ensure_private_dir(&refs)?;
        write_private_file(&sdir.join("SKILL.toon"), skill.toon.as_bytes())?;
        write_private_file(&sdir.join("SKILL.md"), skill.skill_md.as_bytes())?;
        write_private_file(&refs.join("cli.md"), skill.reference_cli_md.as_bytes())?;
        created.push(skill.name.to_string());
    }
    Ok(created)
}

fn validate_safe_relative_ref(skill_root: &Path, rel: &str) -> Result<PathBuf, KgError> {
    if rel.trim().is_empty() || rel.contains('\0') || rel.contains('\\') {
        return Err(KgError::PolicyRejected(format!(
            "invalid reference path '{rel}'"
        )));
    }
    let rel_path = Path::new(rel);
    if rel_path.is_absolute() {
        return Err(KgError::PolicyRejected(format!(
            "absolute reference path rejected: '{rel}'"
        )));
    }
    for comp in rel_path.components() {
        match comp {
            Component::Normal(_) => {}
            Component::ParentDir => {
                return Err(KgError::PolicyRejected(format!(
                    "path traversal '..' rejected in reference '{rel}'"
                )));
            }
            _ => {
                return Err(KgError::PolicyRejected(format!(
                    "non-normalized segment rejected in reference '{rel}'"
                )));
            }
        }
    }
    let root_meta = fs::symlink_metadata(skill_root)?;
    if root_meta.file_type().is_symlink() || !root_meta.is_dir() {
        return Err(KgError::PolicyRejected(
            "skill directory must be a real directory (symlinks rejected)".into(),
        ));
    }
    let canon_root = fs::canonicalize(skill_root)?;
    let mut cur = canon_root.clone();
    for comp in rel_path.components() {
        if let Component::Normal(seg) = comp {
            cur.push(seg);
            let meta = fs::symlink_metadata(&cur).map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    KgError::NotFound(format!("skill reference '{rel}' not found"))
                } else {
                    KgError::Io(e)
                }
            })?;
            if meta.file_type().is_symlink() {
                return Err(KgError::PolicyRejected(format!(
                    "symlink escape rejected in reference '{rel}'"
                )));
            }
        }
    }
    let canon_target = fs::canonicalize(&cur)?;
    if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
        return Err(KgError::PolicyRejected(format!(
            "reference '{rel}' escapes skill root or is not a regular file"
        )));
    }
    Ok(canon_target)
}

fn validate_skill_file_strict(skill_root: &Path, rel: &str) -> Result<PathBuf, KgError> {
    validate_safe_relative_ref(skill_root, rel)
}

fn collect_references(skill_dir: &Path) -> Vec<String> {
    let refs_dir = skill_dir.join("references");
    if !refs_dir.is_dir() {
        return Vec::new();
    }
    let Ok(meta) = fs::symlink_metadata(&refs_dir) else {
        return Vec::new();
    };
    if meta.file_type().is_symlink() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Ok(rd) = fs::read_dir(&refs_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if let Ok(m) = fs::symlink_metadata(&p) {
                if m.is_file() && !m.file_type().is_symlink() {
                    if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
                        let rel = format!("references/{fname}");
                        if validate_skill_file_strict(skill_dir, &rel).is_ok() {
                            out.push(rel);
                        }
                    }
                }
            }
        }
    }
    out.sort();
    out
}

fn parse_toon_desc(toon: &str) -> Option<String> {
    for line in toon.lines() {
        if let Some(d) = line.strip_prefix("D:") {
            let trimmed = d.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

fn extract_skill_desc(
    skill_dir: &Path,
    safe_toon: Option<&Path>,
    safe_md: Option<&Path>,
) -> String {
    let _ = skill_dir;
    if let Some(tp) = safe_toon {
        if let Ok(toon) = fs::read_to_string(tp) {
            if let Some(d) = parse_toon_desc(&toon) {
                return d;
            }
        }
    }
    if let Some(mp) = safe_md {
        if let Ok(md) = fs::read_to_string(mp) {
            for line in md.lines() {
                let t = line.trim();
                if !t.is_empty() && !t.starts_with('#') && t != "---" {
                    return t.chars().take(160).collect();
                }
            }
        }
    }
    String::new()
}

fn candidate_skill_roots(
    home: &BotHome,
    project_dir: Option<&Path>,
) -> Vec<(&'static str, PathBuf)> {
    let mut roots = vec![("canonical", home.skills_dir())];
    if let Some(proj) = project_dir {
        roots.push(("project", proj.join(".agents").join("skills")));
    }
    roots
}

fn load_lifecycle_states(home: &BotHome, bot_slug: Option<&str>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let kg_path = home.kg_db_path();
    if !kg_path.exists() {
        return map;
    }
    if let Ok(kg) = KgDb::open(&kg_path) {
        if let Ok(skills) = kg.list_skills(bot_slug) {
            for s in skills {
                map.insert(s.name, s.state);
            }
        }
    }
    map
}

pub fn list_standalone_skills(
    home: &BotHome,
    project_dir: Option<&Path>,
    bot_slug: Option<&str>,
) -> Result<Vec<StandaloneSkillSummary>, KgError> {
    let _ = ensure_bundled_standalone_skills(home)?;
    let states = load_lifecycle_states(home, bot_slug);
    let mut seen: BTreeMap<String, StandaloneSkillSummary> = BTreeMap::new();

    for (source, root) in candidate_skill_roots(home, project_dir) {
        if !root.is_dir() {
            continue;
        }
        let Ok(rm) = fs::symlink_metadata(&root) else {
            continue;
        };
        if rm.file_type().is_symlink() {
            continue;
        }
        let Ok(rd) = fs::read_dir(&root) else {
            continue;
        };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || validate_skill_name(&name).is_err() {
                continue;
            }
            let lifecycle_state = states.get(&name).cloned();
            // M15: Exclude unapproved/quarantined/stale/draft skills from discovery.
            if !is_lifecycle_state_allowed(lifecycle_state.as_deref()) {
                continue;
            }
            let sdir = entry.path();
            let Ok(meta) = fs::symlink_metadata(&sdir) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_dir() {
                continue;
            }
            // M8: strictly validate SKILL.toon and SKILL.md inside canonical skill root.
            let safe_toon = validate_skill_file_strict(&sdir, "SKILL.toon").ok();
            let safe_md = validate_skill_file_strict(&sdir, "SKILL.md").ok();
            if safe_toon.is_none() && safe_md.is_none() {
                continue;
            }
            // M15: Enforce SKILL.toon <= 1536 bytes stub cap.
            let toon_bytes = if let Some(ref tp) = safe_toon {
                match fs::metadata(tp) {
                    Ok(m) if m.len() <= SKILL_TOON_MAX_BYTES as u64 => m.len() as usize,
                    _ => continue,
                }
            } else {
                0
            };
            seen.insert(
                name.clone(),
                StandaloneSkillSummary {
                    description: extract_skill_desc(
                        &sdir,
                        safe_toon.as_deref(),
                        safe_md.as_deref(),
                    ),
                    source: source.to_string(),
                    has_toon: safe_toon.is_some(),
                    has_skill_md: safe_md.is_some(),
                    toon_bytes,
                    lifecycle_state,
                    references: collect_references(&sdir),
                    name,
                },
            );
        }
    }

    Ok(seen.into_values().collect())
}

pub fn get_standalone_skill(
    home: &BotHome,
    project_dir: Option<&Path>,
    name: &str,
    reference: Option<&str>,
) -> Result<StandaloneSkillDetail, KgError> {
    validate_skill_name(name)?;
    let _ = ensure_bundled_standalone_skills(home)?;
    let states = load_lifecycle_states(home, None);
    let lifecycle_state = states.get(name).cloned();
    // M15: Reject skills whose kg.db lifecycle state is not approved/active/verified.
    if !is_lifecycle_state_allowed(lifecycle_state.as_deref()) {
        return Err(KgError::PolicyRejected(format!(
            "skill '{name}' is in lifecycle state '{}' (must be active/approved/verified)",
            lifecycle_state.as_deref().unwrap_or("unknown")
        )));
    }

    // Project overrides canonical if present
    let mut roots = candidate_skill_roots(home, project_dir);
    roots.reverse();

    for (source, root) in roots {
        if !root.is_dir() {
            continue;
        }
        let Ok(rm) = fs::symlink_metadata(&root) else {
            continue;
        };
        if rm.file_type().is_symlink() {
            continue;
        }
        let sdir = root.join(name);
        if fs::symlink_metadata(&sdir).is_err() {
            continue;
        }
        let sm = fs::symlink_metadata(&sdir)?;
        if sm.file_type().is_symlink() || !sm.is_dir() {
            return Err(KgError::PolicyRejected(format!(
                "skill '{name}' path must be a real directory (symlinks rejected)"
            )));
        }
        let target_rel = reference.unwrap_or("SKILL.md");
        let file_path = validate_skill_file_strict(&sdir, target_rel)?;
        let content = fs::read_to_string(&file_path)?;

        // M8 + M15: Strictly validate SKILL.toon containment and 1536 B cap if present.
        let toon = match fs::symlink_metadata(sdir.join("SKILL.toon")) {
            Ok(_) => {
                let tp = validate_skill_file_strict(&sdir, "SKILL.toon")?;
                let tmeta = fs::metadata(&tp)?;
                if tmeta.len() > SKILL_TOON_MAX_BYTES as u64 {
                    return Err(KgError::PolicyRejected(format!(
                        "skill '{name}' SKILL.toon ({} bytes) exceeds {SKILL_TOON_MAX_BYTES}-byte limit",
                        tmeta.len()
                    )));
                }
                Some(fs::read_to_string(tp)?)
            }
            Err(_) => None,
        };
        let digest = sha256_hex(content.as_bytes());
        return Ok(StandaloneSkillDetail {
            name: name.to_string(),
            source: source.to_string(),
            reference: reference.map(str::to_string),
            content,
            toon,
            sha256: digest,
            lifecycle_state,
        });
    }

    Err(KgError::NotFound(format!(
        "standalone skill '{name}' not found"
    )))
}

fn manifest_path(home: &BotHome) -> PathBuf {
    home.skills_dir().join(FANOUT_MANIFEST_FILENAME)
}

pub fn load_fanout_manifest(home: &BotHome) -> Result<FanoutManifest, KgError> {
    let path = manifest_path(home);
    if !path.exists() {
        return Ok(FanoutManifest::default());
    }
    let meta = fs::symlink_metadata(&path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(KgError::PolicyRejected(
            "fanout-manifest.json must be a regular file".into(),
        ));
    }
    let raw = fs::read_to_string(&path)?;
    Ok(serde_json::from_str(&raw)?)
}

fn save_fanout_manifest(home: &BotHome, manifest: &FanoutManifest) -> Result<(), KgError> {
    ensure_private_dir(&home.skills_dir())?;
    let bytes = serde_json::to_vec_pretty(manifest)?;
    write_private_file(&manifest_path(home), &bytes)?;
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), KgError> {
    ensure_dir_preserve_perms(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let sp = entry.path();
        let meta = fs::symlink_metadata(&sp)?;
        if meta.file_type().is_symlink() {
            return Err(KgError::PolicyRejected(format!(
                "refusing to copy symlink inside skill tree: '{}'",
                sp.display()
            )));
        }
        let dp = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_recursive(&sp, &dp)?;
        } else if meta.is_file() {
            fs::copy(&sp, &dp)?;
        }
    }
    Ok(())
}

/// Copies a user skill directory for backup/restore while preserving internal symlink entries
/// verbatim (never following symlinks out of bounds) (R2-L5).
fn copy_user_dir_preserving_symlinks(src: &Path, dst: &Path) -> Result<(), KgError> {
    ensure_dir_preserve_perms(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let sp = entry.path();
        let meta = fs::symlink_metadata(&sp)?;
        let dp = dst.join(entry.file_name());
        if meta.file_type().is_symlink() {
            #[cfg(unix)]
            {
                let target = fs::read_link(&sp)?;
                std::os::unix::fs::symlink(target, &dp)?;
            }
        } else if meta.is_dir() {
            copy_user_dir_preserving_symlinks(&sp, &dp)?;
        } else if meta.is_file() {
            fs::copy(&sp, &dp)?;
        }
    }
    Ok(())
}

fn hash_skill_tree(root: &Path) -> Result<BTreeMap<String, String>, KgError> {
    let mut out = BTreeMap::new();
    collect_skill_tree_hashes(root, root, &mut out)?;
    Ok(out)
}

fn collect_skill_tree_hashes(
    root: &Path,
    dir: &Path,
    out: &mut BTreeMap<String, String>,
) -> Result<(), KgError> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let p = entry.path();
        let meta = fs::symlink_metadata(&p)?;
        if meta.file_type().is_symlink() {
            let link_t = fs::read_link(&p)?;
            let rel = p
                .strip_prefix(root)
                .map_err(|_| KgError::PolicyRejected("path escaped skill root".into()))?
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel, format!("symlink:{}", link_t.to_string_lossy()));
        } else if meta.is_dir() {
            collect_skill_tree_hashes(root, &p, out)?;
        } else if meta.is_file() {
            let rel = p
                .strip_prefix(root)
                .map_err(|_| KgError::PolicyRejected("path escaped skill root".into()))?
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = fs::read(&p)?;
            out.insert(rel, sha256_hex(&bytes));
        }
    }
    Ok(())
}

fn is_managed_placement_intact(placement: &FanoutPlacement) -> bool {
    let dest = Path::new(&placement.dest_path);
    let Ok(meta) = fs::symlink_metadata(dest) else {
        return false;
    };
    match placement.mode {
        FanoutMode::Symlink => {
            if !meta.file_type().is_symlink() {
                return false;
            }
            let Ok(actual) = fs::read_link(dest) else {
                return false;
            };
            placement
                .symlink_target
                .as_deref()
                .is_some_and(|exp| actual.to_string_lossy() == exp)
        }
        FanoutMode::Copy => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return false;
            }
            if placement.file_digests.is_empty() {
                return false;
            }
            match hash_skill_tree(dest) {
                Ok(observed) => observed == placement.file_digests,
                Err(_) => false,
            }
        }
    }
}

fn remove_path_any(path: &Path) -> Result<(), KgError> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() || meta.is_file() {
        fs::remove_file(path)?;
    } else if meta.is_dir() {
        fs::remove_dir_all(path)?;
    }
    Ok(())
}

pub fn sync_standalone_skills(
    home: &BotHome,
    opts: &FanoutSyncOptions,
) -> Result<FanoutSyncReport, KgError> {
    let _ = ensure_bundled_standalone_skills(home)?;
    let skills = list_standalone_skills(home, opts.project_dir.as_deref(), None)?;
    let base_root = if let Some(ref r) = opts.target_root {
        r.clone()
    } else {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .ok_or_else(|| KgError::InvalidArg("HOME is not set for skills sync".into()))?
    };

    let mut manifest = load_fanout_manifest(home)?;
    let backup_root = home.skills_dir().join(FANOUT_BACKUP_DIRNAME);

    let mut synced = Vec::new();
    let mut skipped_unmanaged = Vec::new();
    let mut backed_up = Vec::new();

    for target in &opts.targets {
        let rel_dir = resolve_fanout_target_rel_dir(target)?;
        let target_dir = base_root.join(rel_dir);
        if !opts.dry_run {
            // L8: NEVER chmod 0700 an existing user skills directory.
            ensure_dir_preserve_perms(&target_dir)?;
        }
        for skill in &skills {
            let src_dir = if skill.source == "project" {
                opts.project_dir
                    .as_deref()
                    .map(|p| p.join(".agents").join("skills").join(&skill.name))
                    .unwrap_or_else(|| home.skills_dir().join(&skill.name))
            } else {
                home.skills_dir().join(&skill.name)
            };
            let dest = target_dir.join(&skill.name);
            let dest_str = dest.to_string_lossy().to_string();
            let exists = fs::symlink_metadata(&dest).is_ok();
            let existing_placement = manifest
                .placements
                .iter()
                .find(|p| p.dest_path == dest_str)
                .cloned();

            if exists && !opts.force {
                match existing_placement {
                    None => {
                        skipped_unmanaged.push(dest_str);
                        continue;
                    }
                    Some(ref p) if !is_managed_placement_intact(p) => {
                        // H12: user modified/added files or replaced managed copy — refuse overwrite.
                        skipped_unmanaged.push(dest_str);
                        continue;
                    }
                    Some(_) => {}
                }
            }

            let mut backup_path_opt: Option<String> = existing_placement
                .as_ref()
                .and_then(|p| p.backup_path.clone());
            let mut backup_symlink_target: Option<String> = existing_placement
                .as_ref()
                .and_then(|p| p.backup_symlink_target.clone());

            if !opts.dry_run {
                if exists
                    && opts.force
                    && (existing_placement.is_none()
                        || existing_placement
                            .as_ref()
                            .is_some_and(|p| !is_managed_placement_intact(p)))
                {
                    let meta = fs::symlink_metadata(&dest)?;
                    let has_original_backup =
                        backup_path_opt.is_some() || backup_symlink_target.is_some();
                    if has_original_backup {
                        // R2-H4: NEVER overwrite or clear the first original user backup or symlink target.
                        // Archive subsequent overwritten edits under a separate timestamped/numbered directory.
                        let edit_slug = format!(
                            "{}-{}",
                            now_iso().replace([':', '.'], "-"),
                            &sha256_hex(format!("{dest_str}:{}", synced.len()).as_bytes())[..8]
                        );
                        let edits_dir = backup_root
                            .join(format!("{target}-{}", skill.name))
                            .join("edits")
                            .join(edit_slug);
                        if meta.file_type().is_symlink() {
                            ensure_private_dir(&edits_dir)?;
                            let link_target = fs::read_link(&dest)?;
                            let target_s = link_target.to_string_lossy().to_string();
                            write_private_file(
                                &edits_dir.join("symlink_target.txt"),
                                target_s.as_bytes(),
                            )?;
                            backed_up.push(format!("edit-symlink:{target_s}"));
                        } else if meta.is_dir() {
                            if let Some(parent) = edits_dir.parent() {
                                ensure_private_dir(parent)?;
                            }
                            copy_user_dir_preserving_symlinks(&dest, &edits_dir)?;
                            backed_up.push(edits_dir.to_string_lossy().to_string());
                        } else if meta.is_file() {
                            ensure_private_dir(&edits_dir)?;
                            fs::copy(&dest, edits_dir.join("file"))?;
                            backed_up.push(edits_dir.to_string_lossy().to_string());
                        }
                    } else if meta.file_type().is_symlink() {
                        // H12: Record actual symlink target so unsync restores the user symlink cleanly.
                        let link_target = fs::read_link(&dest)?;
                        let target_s = link_target.to_string_lossy().to_string();
                        backup_symlink_target = Some(target_s.clone());
                        backup_path_opt = None;
                        backed_up.push(format!("symlink:{target_s}"));
                    } else {
                        let bdir = backup_root
                            .join(format!("{target}-{}", skill.name))
                            .join(&sha256_hex(dest_str.as_bytes())[..12]);
                        remove_path_any(&bdir)?;
                        if let Some(parent) = bdir.parent() {
                            ensure_private_dir(parent)?;
                        }
                        if meta.is_dir() {
                            copy_user_dir_preserving_symlinks(&dest, &bdir)?;
                        } else if meta.is_file() {
                            fs::copy(&dest, &bdir)?;
                        }
                        backup_symlink_target = None;
                        backup_path_opt = Some(bdir.to_string_lossy().to_string());
                        backed_up.push(bdir.to_string_lossy().to_string());
                    }
                }

                remove_path_any(&dest)?;
                let mut file_digests = BTreeMap::new();
                let mut symlink_target = None;
                match opts.mode {
                    FanoutMode::Symlink => {
                        #[cfg(unix)]
                        {
                            std::os::unix::fs::symlink(&src_dir, &dest)?;
                            symlink_target = Some(src_dir.to_string_lossy().to_string());
                        }
                        #[cfg(not(unix))]
                        {
                            copy_dir_recursive(&src_dir, &dest)?;
                            file_digests = hash_skill_tree(&dest)?;
                        }
                    }
                    FanoutMode::Copy => {
                        copy_dir_recursive(&src_dir, &dest)?;
                        file_digests = hash_skill_tree(&dest)?;
                    }
                }
                manifest.placements.retain(|p| p.dest_path != dest_str);
                manifest.placements.push(FanoutPlacement {
                    skill_name: skill.name.clone(),
                    target: target.clone(),
                    mode: opts.mode,
                    dest_path: dest_str.clone(),
                    source_path: src_dir.to_string_lossy().to_string(),
                    backup_path: backup_path_opt,
                    backup_symlink_target,
                    file_digests,
                    symlink_target,
                    placed_at: now_iso(),
                });
                // H12: Persist manifest incrementally after EACH placement.
                manifest.updated_at = now_iso();
                save_fanout_manifest(home, &manifest)?;
            }
            synced.push(dest_str);
        }
    }

    Ok(FanoutSyncReport {
        dry_run: opts.dry_run,
        mode: opts.mode.as_str().to_string(),
        targets: opts.targets.clone(),
        synced,
        skipped_unmanaged,
        backed_up,
        manifest_path: manifest_path(home).to_string_lossy().to_string(),
    })
}

pub fn unsync_standalone_skills(
    home: &BotHome,
    targets_filter: Option<&[String]>,
) -> Result<FanoutUnsyncReport, KgError> {
    let mut manifest = load_fanout_manifest(home)?;
    let mut kept = Vec::new();
    let mut removed = Vec::new();
    let mut restored = Vec::new();
    let mut skipped_missing = Vec::new();
    let mut skipped_modified = Vec::new();

    let original = std::mem::take(&mut manifest.placements);
    for (idx, p) in original.iter().enumerate() {
        if let Some(filter) = targets_filter {
            if !filter.iter().any(|t| t == &p.target) {
                kept.push(p.clone());
                continue;
            }
        }
        let dest = Path::new(&p.dest_path);
        if fs::symlink_metadata(dest).is_ok() {
            // H12: Refuse to delete placements modified or replaced by the user.
            if !is_managed_placement_intact(p) {
                skipped_modified.push(p.dest_path.clone());
                kept.push(p.clone());
                continue;
            }
            remove_path_any(dest)?;
            removed.push(p.dest_path.clone());
        } else {
            skipped_missing.push(p.dest_path.clone());
        }

        if let Some(ref sym_target) = p.backup_symlink_target {
            if let Some(parent) = dest.parent() {
                ensure_dir_preserve_perms(parent)?;
            }
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(sym_target, dest)?;
                restored.push(p.dest_path.clone());
            }
        } else if let Some(ref bpath_s) = p.backup_path {
            let bpath = Path::new(bpath_s);
            if bpath.exists() {
                if let Some(parent) = dest.parent() {
                    ensure_dir_preserve_perms(parent)?;
                }
                if bpath.is_dir() {
                    copy_user_dir_preserving_symlinks(bpath, dest)?;
                } else {
                    fs::copy(bpath, dest)?;
                }
                let _ = remove_path_any(bpath);
                restored.push(p.dest_path.clone());
            }
        }

        // Persist updated manifest incrementally (preserving unprocessed placements).
        let mut snap = manifest.clone();
        snap.placements.extend(kept.iter().cloned());
        snap.placements.extend(original[idx + 1..].iter().cloned());
        snap.updated_at = now_iso();
        let _ = save_fanout_manifest(home, &snap);
    }

    manifest.placements = kept;
    manifest.updated_at = now_iso();
    save_fanout_manifest(home, &manifest)?;

    Ok(FanoutUnsyncReport {
        removed,
        restored,
        skipped_missing,
        skipped_modified,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_store::random_hex;

    fn tmp_dir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("jeo-skills-{tag}-{}", random_hex(5).unwrap()));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn bundled_skills_have_zero_orca_refs_compact_toon_and_valid_cli_examples() {
        for s in &BUNDLED_STANDALONE_SKILLS {
            assert!(
                s.toon.len() <= SKILL_TOON_MAX_BYTES as usize,
                "{} toon too large",
                s.name
            );
            for (label, text) in [
                ("description", s.description),
                ("toon", s.toon),
                ("skill_md", s.skill_md),
                ("cli_md", s.reference_cli_md),
            ] {
                assert!(
                    !text.to_ascii_lowercase().contains("orca"),
                    "bundled skill '{}' {label} contains forbidden 'orca' reference",
                    s.name
                );
            }
        }
        // M14: Ensure stale invalid item CLI examples are gone.
        let items_skill = BUNDLED_STANDALONE_SKILLS
            .iter()
            .find(|s| s.name == "items")
            .unwrap();
        assert!(!items_skill.skill_md.contains("item add --bot"));
        assert!(!items_skill.skill_md.contains("--choice"));
        assert!(!items_skill.reference_cli_md.contains("item add --bot"));
        assert!(!items_skill
            .reference_cli_md
            .contains("item comment <id> --text"));
        assert!(items_skill.reference_cli_md.contains("item add <title>"));
        assert!(items_skill
            .reference_cli_md
            .contains("item comment <id> <message>"));
        // M14: Parse every documented `jeo-bot ` command across all bundled skills and assert known subcommand/flag contracts.
        for s in &BUNDLED_STANDALONE_SKILLS {
            for doc in [s.skill_md, s.reference_cli_md] {
                for line in doc.lines() {
                    let trimmed = line.trim().trim_matches('`');
                    if let Some(rest) = trimmed.strip_prefix("jeo-bot ") {
                        let toks: Vec<&str> = rest.split_whitespace().collect();
                        if toks.is_empty() {
                            continue;
                        }
                        match toks[0] {
                            "item" | "items" => {
                                if toks.get(1) == Some(&"add") {
                                    assert!(
                                        toks.get(2).is_some_and(|x| !x.starts_with("--")),
                                        "item add must take positional title: {line}"
                                    );
                                }
                                if toks.get(1) == Some(&"comment") {
                                    assert!(
                                        !toks.contains(&"--text"),
                                        "item comment uses positional message: {line}"
                                    );
                                }
                                if toks.get(1) == Some(&"answer") {
                                    assert!(
                                        !toks.contains(&"--choice"),
                                        "item answer uses --option: {line}"
                                    );
                                }
                            }
                            "worktree" | "orch" | "session" | "sessions" | "mcp" | "bot"
                            | "plugin" | "plugins" | "skills" | "skill" => {}
                            other => panic!(
                                "unexpected CLI command '{other}' in bundled skill '{}': {line}",
                                s.name
                            ),
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn get_and_list_reject_traversal_symlink_escape_and_oversized_toon() {
        let base = tmp_dir("escape");
        let home = BotHome::new(base.join("bot-home"));
        home.init().unwrap();
        let _ = ensure_bundled_standalone_skills(&home).unwrap();

        let ok =
            get_standalone_skill(&home, None, "git-worktree", Some("references/cli.md")).unwrap();
        assert!(ok.content.contains("jeo-bot worktree create"));
        assert!(
            get_standalone_skill(&home, None, "git-worktree", Some("../items/SKILL.md")).is_err()
        );
        assert!(get_standalone_skill(&home, None, "git-worktree", Some("/etc/passwd")).is_err());
        assert!(get_standalone_skill(&home, None, "../etc", None).is_err());

        // M15: oversized SKILL.toon excluded from list and rejected by get
        let big = home.skills_dir().join("too-big");
        fs::create_dir_all(&big).unwrap();
        fs::write(big.join("SKILL.md"), "# big\n").unwrap();
        fs::write(big.join("SKILL.toon"), "x".repeat(2000)).unwrap();
        assert!(list_standalone_skills(&home, None, None)
            .unwrap()
            .iter()
            .all(|s| s.name != "too-big"));
        assert!(get_standalone_skill(&home, None, "too-big", None).is_err());

        // M8: symlinked SKILL.toon rejected in list and get
        #[cfg(unix)]
        {
            let secret = base.join("outside.txt");
            fs::write(&secret, "D:SECRET_LEAK\n").unwrap();
            let sym_sk = home.skills_dir().join("sym-toon");
            fs::create_dir_all(&sym_sk).unwrap();
            std::os::unix::fs::symlink(&secret, sym_sk.join("SKILL.toon")).unwrap();
            assert!(list_standalone_skills(&home, None, None)
                .unwrap()
                .iter()
                .all(|s| s.name != "sym-toon"));
            assert!(get_standalone_skill(&home, None, "sym-toon", None).is_err());
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn sync_protects_user_edits_preserves_symlink_backups_and_dir_perms() {
        let base = tmp_dir("fanout");
        let home = BotHome::new(base.join("bot-home"));
        let fake_user_home = base.join("user-home");
        home.init().unwrap();
        let skills_target = fake_user_home.join(".claude").join("skills");
        fs::create_dir_all(&skills_target).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&skills_target, fs::Permissions::from_mode(0o755)).unwrap();
        }

        // First copy sync
        let rep = sync_standalone_skills(
            &home,
            &FanoutSyncOptions {
                targets: vec!["claude".into()],
                mode: FanoutMode::Copy,
                dry_run: false,
                force: false,
                target_root: Some(fake_user_home.clone()),
                project_dir: None,
            },
        )
        .unwrap();
        assert_eq!(rep.synced.len(), 5);

        // L8: directory mode must remain 0755 (not chmod 0700)
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&skills_target).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o755);
        }

        // H12: user edits managed copy -> re-sync skips AND unsync refuses to delete
        let edited_skill = skills_target.join("git-worktree").join("USER_NOTE.txt");
        fs::write(&edited_skill, "KEEP_ME").unwrap();
        let resync = sync_standalone_skills(
            &home,
            &FanoutSyncOptions {
                targets: vec!["claude".into()],
                mode: FanoutMode::Copy,
                dry_run: false,
                force: false,
                target_root: Some(fake_user_home.clone()),
                project_dir: None,
            },
        )
        .unwrap();
        assert_eq!(resync.skipped_unmanaged.len(), 1);
        assert!(edited_skill.is_file());

        let unsync = unsync_standalone_skills(&home, None).unwrap();
        assert_eq!(unsync.removed.len(), 4);
        assert_eq!(unsync.skipped_modified.len(), 1);
        assert!(edited_skill.is_file());

        // H12: --force over a user symlink backs up and restores the actual symlink target
        #[cfg(unix)]
        {
            let custom_target = base.join("custom-skill");
            fs::create_dir_all(&custom_target).unwrap();
            fs::write(custom_target.join("SKILL.md"), "CUSTOM_LINK").unwrap();
            let link_dest = skills_target.join("items");
            std::os::unix::fs::symlink(&custom_target, &link_dest).unwrap();

            let forced = sync_standalone_skills(
                &home,
                &FanoutSyncOptions {
                    targets: vec!["claude".into()],
                    mode: FanoutMode::Copy,
                    dry_run: false,
                    force: true,
                    target_root: Some(fake_user_home.clone()),
                    project_dir: None,
                },
            )
            .unwrap();
            assert!(!forced.backed_up.is_empty());
            // R2-H4: Second --force after editing managed copy MUST preserve original symlink target!
            fs::write(link_dest.join("EDITED_AFTER_FORCE.txt"), "SECOND_EDIT").unwrap();
            let _ = sync_standalone_skills(
                &home,
                &FanoutSyncOptions {
                    targets: vec!["claude".into()],
                    mode: FanoutMode::Copy,
                    dry_run: false,
                    force: true,
                    target_root: Some(fake_user_home.clone()),
                    project_dir: None,
                },
            )
            .unwrap();
            let _ = unsync_standalone_skills(&home, None).unwrap();
            let restored_target = fs::read_link(&link_dest).unwrap();
            assert_eq!(restored_target, custom_target);

            // R2-H4: Double --force on a user directory skill preserves exact original contents.
            let dir_skill = skills_target.join("sessions");
            fs::create_dir_all(&dir_skill).unwrap();
            fs::write(dir_skill.join("ORIG.txt"), "ORIGINAL_USER_DIR").unwrap();
            // R2-L5: Include an internal symlink inside the user skill directory.
            std::os::unix::fs::symlink("ORIG.txt", dir_skill.join("ORIG_LINK.txt")).unwrap();
            let _ = sync_standalone_skills(
                &home,
                &FanoutSyncOptions {
                    targets: vec!["claude".into()],
                    mode: FanoutMode::Copy,
                    dry_run: false,
                    force: true,
                    target_root: Some(fake_user_home.clone()),
                    project_dir: None,
                },
            )
            .unwrap();
            fs::write(dir_skill.join("MANAGED_EDIT.txt"), "OVERWRITTEN").unwrap();
            let _ = sync_standalone_skills(
                &home,
                &FanoutSyncOptions {
                    targets: vec!["claude".into()],
                    mode: FanoutMode::Copy,
                    dry_run: false,
                    force: true,
                    target_root: Some(fake_user_home.clone()),
                    project_dir: None,
                },
            )
            .unwrap();
            let _ = unsync_standalone_skills(&home, None).unwrap();
            assert_eq!(
                fs::read_to_string(dir_skill.join("ORIG.txt")).unwrap(),
                "ORIGINAL_USER_DIR"
            );
            assert_eq!(
                fs::read_link(dir_skill.join("ORIG_LINK.txt")).unwrap(),
                PathBuf::from("ORIG.txt")
            );
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn bundled_connector_skills_are_orca_free_bounded_and_bind_unbind() {
        for s in &BUNDLED_CONNECTOR_SKILLS {
            assert!(
                s.toon.len() <= SKILL_TOON_MAX_BYTES as usize,
                "{} SKILL.toon exceeds 1536 bytes",
                s.name
            );
            for field in [s.description, s.toon, s.skill_md, s.reference_cli_md] {
                assert!(
                    !field.to_ascii_lowercase().contains("orca"),
                    "connector skill '{}' must have zero orca references",
                    s.name
                );
            }
        }
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-conn-skill-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(dir.clone());
        let bound = bind_connector_skill(&home, "github").unwrap();
        assert_eq!(bound, "connector-github");
        let list = list_standalone_skills(&home, None, None).unwrap();
        assert!(list.iter().any(|x| x.name == "connector-github"));
        assert!(unbind_connector_skill(&home, "github").unwrap());
        let list2 = list_standalone_skills(&home, None, None).unwrap();
        assert!(!list2.iter().any(|x| x.name == "connector-github"));
        let rep = sync_connector_skills(&home, &["slack".into(), "webhook".into()]).unwrap();
        assert_eq!(rep.active, vec!["connector-slack", "connector-webhook"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn h12_user_written_connector_skill_is_preserved_and_inspect_is_read_only() {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-h12-skill-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(dir.clone());
        let user_skill = home.skills_dir().join("connector-linear");
        fs::create_dir_all(&user_skill).unwrap();
        let custom_md = "# my custom linear skill\n";
        fs::write(user_skill.join("SKILL.md"), custom_md).unwrap();

        // Bind must preserve user-written directory lacking `.managed-connector`.
        let bound = bind_connector_skill(&home, "linear").unwrap();
        assert_eq!(bound, "connector-linear");
        assert_eq!(
            fs::read_to_string(user_skill.join("SKILL.md")).unwrap(),
            custom_md
        );
        assert!(!user_skill.join(".managed-connector").exists());
        assert!(!user_skill.join("SKILL.toon").exists());

        // Sync and unbind must never delete user-owned skill.
        let rep = sync_connector_skills(&home, &["linear".into()]).unwrap();
        assert_eq!(rep.active, vec!["connector-linear"]);
        assert!(rep.bound.is_empty());
        assert!(!unbind_connector_skill(&home, "linear").unwrap());
        assert_eq!(
            fs::read_to_string(user_skill.join("SKILL.md")).unwrap(),
            custom_md
        );

        // Read-only inspect on fresh home creates zero files or directories.
        let clean_dir = std::env::temp_dir().join(format!(
            "jeo-bot-h12-ro-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let clean_home = BotHome::new(clean_dir.clone());
        let inspected = inspect_connector_skills(&clean_home, &["github".into(), "slack".into()]);
        assert!(inspected.active.is_empty());
        assert!(inspected.bound.is_empty());
        assert!(inspected.unbound.is_empty());
        assert!(!clean_dir.exists());

        // L-N6: Edited managed skill survives unbind; only `.managed-connector` is released.
        let _ = bind_connector_skill(&home, "github").unwrap();
        let gh_dir = home.skills_dir().join("connector-github");
        assert!(gh_dir.join(".managed-connector").exists());
        let user_edit = "# my edited github skill\n";
        fs::write(gh_dir.join("SKILL.md"), user_edit).unwrap();
        assert!(!unbind_connector_skill(&home, "github").unwrap());
        assert_eq!(
            fs::read_to_string(gh_dir.join("SKILL.md")).unwrap(),
            user_edit
        );
        assert!(!gh_dir.join(".managed-connector").exists());

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&clean_dir);
    }
}
