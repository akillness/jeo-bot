//! What `--help` shows.
//!
//! [`COMMANDS`] has every command with its real options. The test below asks the parsers of all
//! commands, so an option can neither be missing here nor be made up. [`takes_value`] reads the
//! same list, so nothing else has to know which options come with a value.

use crate::{format_tui_help, is_option, mobile, team, VERSION};

struct Command {
    /// The words behind `jbs`, such as `room create`. A command with others below it, such as
    /// `room`, only stands for them.
    path: &'static str,
    args: &'static str,
    about: &'static str,
    /// Each option as `--name <value>  What it does`.
    options: &'static [&'static [&'static str]],
}

const fn group(path: &'static str, about: &'static str) -> Command {
    command(path, "", about, &[])
}

const fn command(
    path: &'static str,
    args: &'static str,
    about: &'static str,
    options: &'static [&'static [&'static str]],
) -> Command {
    Command {
        path,
        args,
        about,
        options,
    }
}

const JSON: &str = "--json  The answer in a form for scripts";
const DRY_RUN: &str = "--dry-run  Test without an AI: every answer is sample text";
const CLAUDE_DIR: &str = "--claude-config-dir <dir>  Another settings folder for claude";
const AGENT: &str = "--agent <name>  agy, claude, codex, jeo, gemini, opencode or pi";
const THINKING: &str = "--thinking <level>  auto, off, low, medium, high or max";
const REASON: &str = "--reason <text>  Why, for the history";
const BOT_ONLY: &str = "--bot <bot>  Only this bot";
const CONFIRM: &str = "--confirm-owner  Say yes in advance where the bot would ask";
const SKIP_OLLAMA: &str = "--skip-ollama-probe  Do not look for models on this computer";
const SYNC_ROUTER: &str = "--sync-router  Update the list of the router too";

const ONLY_JSON: &[&[&str]] = &[&[JSON]];
/// The options for the AI of `docs/CLI.md`.
const AI: &[&str] = &[
    "--provider <name>  The AI, such as claude-cli, openai, ollama or router",
    "--profile <name>  What the router looks for: default, fast, coding, reasoning, cheap or local",
    "--model <name>  The model. Not together with --provider router",
    "--timeout-secs <n>  Stop waiting after so many seconds",
    "--skills-dir <dir>  One more folder with skills",
    CLAUDE_DIR,
    "--mock-reply <bot>=<text>  The sample answer of a bot with --dry-run",
];
const TALK: &[&str] = &[
    AGENT,
    "--account <name>  The account of the agent",
    "--role chat|coding  Answer questions, or work on files",
    "--workspace <dir>  The folder for this conversation",
    THINKING,
    CONFIRM,
    DRY_RUN,
];
/// `create` and `edit`.
const BOT: &[&str] = &[
    "--name <name>  What you see in the list",
    "--description <text>  What the bot is for",
    "--access <mode>  readonly, worktree-write (may change files) or full",
    "--workspace <dir>  The folder where it reads",
    "--coding-workspace <dir>  The folder where it may change files",
    "--provider <name>  Its AI, such as claude-cli, openai, ollama or router",
    AGENT,
    "--account <name>  The account of the agent",
    "--orca-account <name>  An account in Orca",
    "--model <name>  Its model",
    THINKING,
    "--role chat|coding  Answer questions, or work on files",
    "--avatar <name>  jeo, nubi, dalkak, kkom, tok, jaekkak, memo or pixel",
    "--soul-file <path>  Its personality, from a text file",
    "--tools <a,b>  Which of these it may use: read, find, search, ls, jeox",
    "--skills <a,b>  Which skills it may use",
    "--skills-dir <dir>  One more folder with skills",
    "--allow-mcp  It may use tools from other programs although it only reads",
    JSON,
];
const FIRST_AIS: &[&str] = &[
    "--providers <a,b>  These AIs in this order, instead of all that are ready",
    "--strategy <name>  task_auto, priority, cost or local_first",
    THINKING,
    CLAUDE_DIR,
    SKIP_OLLAMA,
    JSON,
];
const LOGIN: &[&str] = &[
    "--device-auth  Sign in with a code on another device",
    "--via-orca  Sign in through Orca",
    "--no-sync  Leave the list of the router as it is",
];
const API_KEY: &[&str] = &[
    "--api-key-stdin  Read the key from another command",
    "--api-key-env <VAR>  Take the key from this environment variable",
    "--local  A server on this computer, without a key",
    "--base-url <url>  The address of the server",
    "--model <name>  Its default model",
    SYNC_ROUTER,
];
const READY: &[&str] = &[
    "--refresh  Ask again instead of using the last answer",
    SKIP_OLLAMA,
    "--skip-local-probe  The same",
    CLAUDE_DIR,
    JSON,
];
const ACCOUNT_AND_MODEL: &[&str] = &[
    AGENT,
    "--account <name>  The account; system is the one of the program itself",
    "--model <name>  The model",
    "--role chat|coding|both  What it is for",
    CLAUDE_DIR,
    JSON,
];
const WAIT: &[&str] = &["--wait  Work on it at once and wait for the end", JSON];

/// In the order of `jbs --help`. `tui` has the options of `chat`, and `mobile` some of `ui`; both
/// have a longer help of their own.
const COMMANDS: &[Command] = &[
    command(
        "tui",
        "",
        "The full screen in the terminal, as without a command",
        &[],
    ),
    command(
        "chat",
        "",
        "Chat line by line",
        &[
            &[
                "--bot <bot>  Chat with this bot",
                "--live  Real answers. This is the default",
                "--plain  Line by line, as always here",
                "--no-tui  The same",
                "--json  Changes nothing here",
            ],
            AI,
            TALK,
        ],
    ),
    command("ask", "<bot> \"<text>\"", "One question, one answer", &[AI, TALK, &[JSON]]),
    group("tasks", "Work that runs or waits for your OK"),
    command(
        "tasks list",
        "",
        "The newest tasks",
        &[&[
            BOT_ONLY,
            "--state <state>  queued, running, needs_confirm, done, failed or cancelled",
            "--limit <n>  How many (50)",
            JSON,
        ]],
    ),
    command(
        "tasks show",
        "<id>",
        "One task: question, answers to choose, result and steps",
        &[&["--events-limit <n>  How many steps (50)", JSON]],
    ),
    command(
        "tasks submit",
        "<bot> \"<text>\"",
        "Put a task into the list; it runs while jbs or jbs ui is open",
        &[
            &[
                "--require-confirm  Ask me before it starts",
                "--title <text>  Its name in the list",
                "--followup <id>  Go on from this task",
                THINKING,
                DRY_RUN,
                JSON,
            ],
            AI,
        ],
    ),
    command(
        "tasks confirm",
        "<id> <answer>",
        "Answer a question by its number; 1 is yes",
        ONLY_JSON,
    ),
    command("tasks cancel", "<id>", "Stop a task", &[&[REASON, JSON]]),
    command(
        "create",
        "<name>",
        "A new bot. It can only read, and its folder is the current one",
        &[
            &[
                "--slug <short-name>  Its short name, if not made from the name",
                "--template <name>  secretary, coding-reviewer, release-ops, research-analyst or \
                 triage-assistant",
            ],
            BOT,
        ],
    ),
    command("list", "", "All bots", ONLY_JSON),
    command("show", "<bot>", "The settings of a bot", ONLY_JSON),
    command(
        "edit",
        "<bot>",
        "Change a bot",
        &[
            &[
                "--pause  Stop it from working",
                "--resume  Wake it again",
                "--clear <what>  Back to the default: avatar, tools, skills, skills-dirs, \
                 provider, agent or role",
            ],
            BOT,
        ],
    ),
    command(
        "rm",
        "<bot>",
        "Remove a bot",
        &[&["--yes  Do not ask, also if team runs go with it", JSON]],
    ),
    command(
        "bot",
        "create|list|show|edit|rm",
        "The same commands as jbs create, list, show, edit and rm",
        &[],
    ),
    group("team", "One bot leads, the others do what they are good at"),
    command(
        "team status",
        "",
        "Members, what they can do now, and open runs",
        ONLY_JSON,
    ),
    command("team enable", "", "Switch the team on", ONLY_JSON),
    command("team disable", "", "Switch the team off", ONLY_JSON),
    command("team host", "<bot|none>", "Choose the bot that leads", ONLY_JSON),
    command(
        "team add",
        "<bot>...",
        "Add bots, or change their part in the team",
        &[&[
            "--title <text>  Job title",
            "--skills <a,b>  Words from a request that point to this bot",
            "--use-when <text>  When it is the right one",
            "--avoid-when <text>  When it is not",
            "--priority <0-10>  The higher one wins when two fit",
            "--max-parallel <1-3>  How many parts it does at once",
            "--mode <mode>  How its work runs, such as router:fast",
            "--allow-coding  It may change files; you confirm each part first",
            "--no-coding  It may not",
            "--on  It gets work",
            "--off  It gets none for now",
            JSON,
        ]],
    ),
    command(
        "team remove",
        "<bot>...",
        "Take bots off the team; the bots stay",
        ONLY_JSON,
    ),
    command(
        "team templates",
        "[install <id>... | install --all]",
        "The starter bots",
        &[&[
            "--all  Install all of them",
            "--korean  With Korean names",
            JSON,
        ]],
    ),
    command(
        "team jev",
        "[off|watch|assist|strict]",
        "How much JEV counts",
        ONLY_JSON,
    ),
    command(
        "team route",
        "\"<text>\"",
        "Who would take a request; nothing runs",
        ONLY_JSON,
    ),
    command(
        "team run",
        "\"<text>\"",
        "Give a request to the team",
        &[&[
            "--session <id>  In this conversation",
            "--no-wait  Do not wait for the end",
            DRY_RUN,
            JSON,
        ]],
    ),
    command(
        "team runs",
        "",
        "The newest runs",
        &[&["--limit <n>  How many (20)", JSON]],
    ),
    command(
        "team show",
        "<run>",
        "One run",
        &[&["--full  Whole answers"], WAIT],
    ),
    command("team why", "<run> [part]", "Why each bot was picked", ONLY_JSON),
    command("team approve", "<run>", "Say yes to a plan", &[WAIT]),
    command(
        "team resolve",
        "<run> <part> <done|retry|stop>",
        "Decide about a part that needs you",
        &[WAIT],
    ),
    command("team cancel", "<run>", "Stop a run", &[&[REASON, JSON]]),
    command(
        "team correct",
        "<run> <part> <bot|host>",
        "Say who should have had a part, for the report",
        ONLY_JSON,
    ),
    command("team report", "", "How well the picks work", ONLY_JSON),
    command(
        "team eval",
        "",
        "Try sample requests against this team",
        &[&[
            "--file <tsv>  Your own list of requests",
            "--jev  Ask JEV too",
            JSON,
        ]],
    ),
    command(
        "code",
        "\"<text>\"",
        "Work on files in this folder; add --confirm-owner to really do it",
        &[&[
            "--confirm-owner  Do it",
            "--dry-run  Only the plan",
            "--workspace <dir>  Another folder",
            AGENT,
            "--account <name>  The account of the agent",
            "--model <name>  The model",
            "--profile <name>  What the router looks for (coding)",
            THINKING,
            "--bot <bot>  With the rights and settings of this bot",
            "--parent-task <id>  Go on from this task",
            "--timeout-secs <n>  Stop after so many seconds",
            CLAUDE_DIR,
            JSON,
        ]],
    ),
    group("room", "Groups of bots that call each other with @"),
    command(
        "room create",
        "<name> --members <a,b>",
        "A new group",
        &[&[
            "--members <a,b>  The bots in it",
            "--max-hops <n>  How often a message is passed on (4)",
            "--max-turns <n>  How many answers one message gets (12)",
            JSON,
        ]],
    ),
    command("room list", "", "All groups with their ids", ONLY_JSON),
    command(
        "room post",
        "<id> \"<text>\"",
        "Write to a group; a bot answers if you call it, such as @jeo",
        &[&["--sender <name>  Who writes (human)", DRY_RUN, JSON], AI],
    ),
    command(
        "room history",
        "<id>",
        "The latest messages",
        &[&["--limit <n>  How many (50)", JSON]],
    ),
    command(
        "room stop",
        "<id>",
        "Stop what is running; later messages start again",
        ONLY_JSON,
    ),
    group("memory", "What bots remember"),
    command(
        "memory add",
        "<bot> \"<fact>\"",
        "Store a fact",
        &[&[
            "--tags <a,b>  Words to find it by",
            "--source <name>  Where it comes from (user)",
            "--force  Also if you deleted it in the last 14 days",
            JSON,
        ]],
    ),
    command(
        "memory list",
        "",
        "Stored facts with their ids",
        &[&[BOT_ONLY, "--limit <n>  How many (50)", JSON]],
    ),
    command(
        "memory search",
        "\"<text>\"",
        "Search the facts",
        &[&[BOT_ONLY, "--limit <n>  How many (20)", JSON]],
    ),
    command("memory stats", "<bot>", "How much there is", ONLY_JSON),
    command(
        "memory compact",
        "<bot>",
        "Move old lines of MEMORY.md to the archive",
        &[&["--keep <n>  How many lines stay (20)", JSON]],
    ),
    command("memory forget", "<id>", "Delete a fact everywhere", ONLY_JSON),
    group("schedule", "Jobs at fixed times"),
    command(
        "schedule add",
        "--bot <bot> --prompt \"<text>\"",
        "A new job, with one of the three times",
        &[&[
            "--bot <bot>  Who does it",
            "--name <name>  Its name in the list",
            "--prompt <text>  What to do",
            "--cron <\"0 9 * * 1-5\">  Minute, hour, day, month and weekday, in UTC",
            "--every-ms <n>  Again after so many milliseconds, at least 1000",
            "--once-at <time>  Once, such as 2027-01-04T09:00:00+09:00",
            "--delivery <where>  slack or discord. Else the answer stays here: on_change, \
             always, on_error or silent",
            "--channel <name>  The channel for slack or discord",
            "--webhook-env <VAR>  Or the variable with its webhook address",
            "--webhook <VAR>  The same",
            JSON,
        ]],
    ),
    command(
        "schedule list",
        "",
        "All jobs, their last run, and which one waits for your OK",
        &[&[BOT_ONLY, JSON]],
    ),
    command(
        "schedule show",
        "<id>",
        "The answers of a job",
        &[&["--limit <n>  How many runs (1)", JSON]],
    ),
    command(
        "schedule tick",
        "",
        "Run what is due now, once",
        &[&[DRY_RUN, JSON], AI],
    ),
    command("schedule remove", "<id>", "Remove a job", ONLY_JSON),
    group("channel", "Slack and Discord"),
    command(
        "channel add",
        "<name> --kind slack|discord --bot <bot>",
        "Connect a channel. The options name variables, never the secrets",
        &[&[
            "--kind slack|discord  Which of the two",
            "--bot <bot>  Who answers",
            "--room <id>  A group that answers",
            "--channel-id <id>  The id of the channel",
            "--token-env <VAR>  The variable with the token of the app",
            "--webhook-env <VAR>  The variable with the webhook address",
            "--signing-secret-env <VAR>  Slack: the variable with the signing secret",
            "--public-key-env <VAR>  Discord: the variable with the public key",
            "--allowed-channels <a,b>  Only these channels",
            "--allowed-users <a,b>  Only these people",
            "--require-mention  Answer only messages with a mention. This is the default",
            "--no-require-mention  Answer every message",
            JSON,
        ]],
    ),
    command(
        "channel list",
        "",
        "What is connected, and which variables are missing",
        ONLY_JSON,
    ),
    command("channel show", "<name>", "One connection", ONLY_JSON),
    command(
        "channel test",
        "<name>",
        "Send a test message",
        &[&[
            "--message <text>  Another text",
            "--dry-run  Send nothing",
            JSON,
        ]],
    ),
    command(
        "channel send",
        "<name> --message \"<text>\"",
        "Post something",
        &[&[
            "--message <text>  The text",
            "--thread-ts <id>  Slack: in this thread",
            "--dry-run  Send nothing",
            JSON,
        ]],
    ),
    command(
        "channel listen",
        "<name>",
        "Answer new messages",
        &[
            &[
                "--once  Look once and end",
                "--interval-secs <n>  Look again after so many seconds, at least 5",
                "--max-polls <n>  End after so many looks",
                "--dry-run  Read only: ask no AI and post nothing",
                JSON,
            ],
            AI,
        ],
    ),
    command("channel remove", "<name>", "Remove the connection", ONLY_JSON),
    group("mcp", "Tools from other programs"),
    command("mcp list", "<bot>", "The servers of a bot", ONLY_JSON),
    command("mcp check", "<bot>", "Check its file tools.json", ONLY_JSON),
    command(
        "mcp call",
        "<bot> <server> <tool>",
        "Call one tool",
        &[&[
            "--args-json <json>  Its values, such as '{\"query\": \"milk\"}'",
            "--confirm-owner  Also if the tool could change something",
            JSON,
        ]],
    ),
    command(
        "login",
        "[name]",
        "Connect an AI. Without a name you choose from a list",
        &[LOGIN, API_KEY, &[JSON]],
    ),
    command("logout", "<name>", "Sign out, or remove the key", ONLY_JSON),
    group("provider", "Keys, models and order of your AIs"),
    command(
        "provider list",
        "",
        "All AIs and whether they are ready",
        &[READY],
    ),
    command(
        "provider models",
        "[name]",
        "Models that can be used",
        &[&["--all  Show the locked ones too"], READY],
    ),
    command(
        "provider test",
        "<name>",
        "Try the connection",
        &[&["--timeout-ms <n>  Give up after so many milliseconds (3000)", JSON]],
    ),
    command(
        "provider set",
        "<name>",
        "Set a key, a model or an address",
        &[API_KEY, &[JSON]],
    ),
    command(
        "provider unset",
        "<name>",
        "Remove them",
        &[&[SYNC_ROUTER, JSON]],
    ),
    command(
        "provider select",
        "<name>",
        "Use this AI first",
        &[&[
            "--bot <bot>  Only for this bot",
            "--model <name>  With this model",
            SYNC_ROUTER,
            CLAUDE_DIR,
            JSON,
        ]],
    ),
    group("auth", "Programs that you sign in to, such as claude or codex"),
    command(
        "auth status",
        "",
        "Sign-ins and Orca accounts",
        &[&["--refresh  Ask again instead of using the last answer", CLAUDE_DIR, JSON]],
    ),
    command("auth login", "<agent>", "Sign in", &[LOGIN, &[JSON]]),
    command("auth logout", "<agent>", "Sign out", ONLY_JSON),
    command(
        "auth models",
        "[agent]",
        "Their models",
        &[&[
            "--all  Show the locked ones too",
            "--refresh  Ask again instead of using the last answer",
            CLAUDE_DIR,
            JSON,
        ]],
    ),
    command(
        "auth select",
        "--agent <agent>",
        "Choose the account, model and role of an agent",
        &[ACCOUNT_AND_MODEL],
    ),
    command(
        "auth sync-router",
        "",
        "Put all signed-in agents into the router",
        &[&[CLAUDE_DIR, JSON]],
    ),
    group("account", "Several accounts of one agent"),
    command(
        "account add",
        "--agent <agent>",
        "Add an account",
        &[&[
            AGENT,
            "--label <name>  Its name",
            "--provider <name>  Only for jeo: anthropic, openai, gemini, antigravity or ollama",
            "--select  Use it from now on",
            "--device-auth  Sign in with a code on another device",
            "--no-sync  Leave the list of the router as it is",
            JSON,
        ]],
    ),
    command(
        "account list",
        "",
        "All accounts",
        &[&[
            "--agent <name>  Only this agent",
            "--refresh  Ask again instead of using the last answer",
            JSON,
        ]],
    ),
    command(
        "account select",
        "--agent <agent> --account <name>",
        "Use this account from now on",
        &[ACCOUNT_AND_MODEL],
    ),
    command(
        "account rm",
        "--agent <agent> --account <name> --confirm-owner",
        "Remove an account and its folder",
        &[&[
            AGENT,
            "--account <name>  The account",
            "--confirm-owner  Yes, remove it",
            JSON,
        ]],
    ),
    group("router", "The order in which your AIs are tried"),
    command(
        "router init",
        "",
        "Make the list from the AIs that are ready",
        &[&["--force  Replace the list that is there"], FIRST_AIS],
    ),
    command("router show", "", "The list", ONLY_JSON),
    command(
        "router add",
        "--provider <name> --model <model>",
        "Add an entry",
        &[&[
            "--provider <name>  The AI",
            "--model <name>  Its model",
            "--profile <name>  What it is for; can be given several times",
            "--priority <n>  The lowest number comes first",
            "--cost free|low|medium|high  What it costs",
            "--api-key-env <VAR>  The variable with its key",
            "--base-url <url>  Its address",
            "--max-context <n>  How many tokens it can read",
            "--cooldown-secs <n>  How long it is left out after failures",
            JSON,
        ]],
    ),
    command(
        "router remove",
        "--provider <name> --model <model>",
        "Remove an entry",
        &[&["--provider <name>  The AI", "--model <name>  Its model", JSON]],
    ),
    command(
        "router test",
        "--prompt \"<text>\"",
        "Which AI would get this text",
        &[&[
            "--prompt <text>  The text",
            "--profile <name>  What to look for",
            "--timeout-secs <n>  Stop waiting after so many seconds",
            CLAUDE_DIR,
            DRY_RUN,
            JSON,
        ]],
    ),
    command(
        "router status",
        "",
        "Which ones can be used now, and which ones failed",
        &[&[CLAUDE_DIR, JSON]],
    ),
    command(
        "router reset-health",
        "",
        "Forget the failures",
        &[&["--provider <name>  Only of this AI", JSON]],
    ),
    command(
        "setup",
        "",
        "Set up the AIs, a bot and a channel with a few questions",
        &[
            &[
                "--yes  Ask nothing and take what fits",
                "-y  The same",
                "--non-interactive  The same",
                "--default-bot <name>  The bot to create (secretary)",
                "--workspace <dir>  Its folder",
                "--force  Replace an existing router.json",
                "--dry-run  Show what it finds and write nothing",
            ],
            FIRST_AIS,
        ],
    ),
    command(
        "ui",
        "",
        "The page in the browser",
        &[&[
            "--bot <bot>  The bot for requests of other programs that name no bot",
            "--port <n>  Its port (4789)",
            "--host <address>  Where it listens (127.0.0.1)",
            "--token-file <path>  Your own token, from a file that only you can read",
            "--token-env <VAR>  Your own token, from an environment variable",
            "--public-origin <https://host>  The public address of your own tunnel",
            "--rate-limit <n>  Requests per minute (120)",
            "--allow-non-loopback  Needed when --host lets other computers in",
            "--no-executor  Show the work, but run nothing",
            DRY_RUN,
        ]],
    ),
    command(
        "mobile",
        "[start|status|off]",
        "Use JeoBts on your phone, with a QR code to scan",
        &[],
    ),
    command(
        "service",
        "install|uninstall|start|stop|status|logs",
        "The page in the background, now and at every login",
        &[&[
            "--port <n>  Its port (4789)",
            "--lines <n>  How many lines of the log (100)",
            "--dry-run  Show what would be written or run",
            "--json  Output status as JSON",
        ]],
    ),
    command(
        "serve",
        "",
        "Your AIs for other programs, like the OpenAI and the Anthropic API",
        &[&[
            "--port <n>  Its port (7878)",
            "--host <address>  Where it listens (127.0.0.1)",
            "--ui  The page on the same port",
            "--public-origin <https://host>  The public address of your own tunnel",
            "--rate-limit <n>  Requests per minute (60)",
            "--allow-non-loopback  Needed when --host lets other computers in",
            "--token <token>  Another token. Other programs can see it here, so better leave it out",
        ]],
    ),
    command(
        "proxy-key",
        "[show|rotate]",
        "The key for other programs that use jbs serve",
        &[],
    ),
    group("evolve", "Skills, learned facts, JEV and screen control"),
    command(
        "evolve status",
        "",
        "All of it in one view",
        &[&[BOT_ONLY, JSON]],
    ),
    group("evolve skill", "Skills of the bots"),
    command(
        "evolve skill list",
        "[bot]",
        "Skills and their state",
        &[&[BOT_ONLY, JSON]],
    ),
    command(
        "evolve skill approve",
        "<bot> <skill> --confirm-owner",
        "Let the bot use a skill",
        &[&["--confirm-owner  Yes, do it", JSON]],
    ),
    command(
        "evolve skill quarantine",
        "<bot> <skill>",
        "Set a skill aside",
        &[&[REASON, JSON]],
    ),
    command(
        "evolve skill restore",
        "<bot> --batch <id>",
        "Bring back what was set aside",
        &[&["--batch <id>  Which ones", JSON]],
    ),
    command(
        "evolve skill retire",
        "<bot> <skill> --confirm-owner",
        "Take a skill out for good, 14 days after it was set aside",
        &[&[
            "--confirm-owner  Yes, do it",
            "--quarantine-days <n>  No longer counts",
            JSON,
        ]],
    ),
    group("evolve kg", "Learned facts"),
    command(
        "evolve kg stats",
        "",
        "How many learned facts there are",
        &[&[BOT_ONLY, JSON]],
    ),
    command(
        "evolve kg search",
        "<bot> \"<text>\"",
        "Search the learned facts",
        &[&["--budget <n>  How many characters at most", JSON]],
    ),
    command(
        "evolve kg ontology",
        "<bot>",
        "The kinds of facts and their connections",
        ONLY_JSON,
    ),
    command(
        "evolve kg rollback",
        "<bot> --version <n>",
        "Back to an earlier version",
        &[&["--version <n>  Which one", JSON]],
    ),
    command(
        "evolve kg export-turtle",
        "<bot>",
        "Print the facts in the Turtle format",
        ONLY_JSON,
    ),
    group("evolve jev", "JEV, which helps to choose"),
    command(
        "evolve jev status",
        "",
        "Is JEV on, and can it be reached",
        &[&["--probe  Ask it now", JSON]],
    ),
    command(
        "evolve jev shadow-report",
        "",
        "How often JEV and the rules agreed",
        ONLY_JSON,
    ),
    group("evolve code", "The code in the folder of a bot"),
    command(
        "evolve code index",
        "<bot>",
        "Read the code in the folder of a bot",
        ONLY_JSON,
    ),
    command(
        "evolve code search",
        "<bot> \"<text>\"",
        "Search that code",
        &[&["--limit <n>  How many places", JSON]],
    ),
    command(
        "evolve cua-status",
        "",
        "Screen control: is it on, and what was refused",
        &[&[BOT_ONLY, "--limit <n>  How many refusals (40)", JSON]],
    ),
    command(
        "evolve cua-eval",
        "<bot>",
        "Try the rules for screen control on one step; nothing is done",
        &[&[
            "--action <name>  The step, such as click, type or keypress",
            "--input-json <json>  The whole step at once",
            "--app <name>  The program",
            "--bundle-id <id>  Its id on macOS",
            "--url <url>  The address of the page",
            "--page-origin <origin>  Where the page comes from",
            "--form-action-origin <origin>  Where its form goes to",
            "--text <text>  What is typed",
            "--chord <keys>  Which keys are pressed",
            "--target-fingerprint <text>  What the button or field looks like",
            "--session <id>  Which session",
            "--password-input  It is a field for a password",
            "--secure-input  The system protects the input",
            "--oauth-flow  It is a sign-in",
            "--payment-flow  It is a payment",
            "--probe-failed  The screen could not be read",
            "--confirm-owner  The owner has said yes",
            JSON,
        ]],
    ),
    command(
        "init",
        "",
        "Create the folder ~/.jeo-bot and list the next steps",
        ONLY_JSON,
    ),
    command(
        "doctor",
        "",
        "Check the folder, the database, sign-ins, keys and rules",
        &[&[CLAUDE_DIR, JSON]],
    ),
    group("policy", "The rules of JeoBts"),
    command(
        "policy verify",
        "",
        "Run the rules of JeoBts against test cases",
        ONLY_JSON,
    ),
    group("orch", "How background work is started"),
    command(
        "orch status",
        "",
        "What is used now",
        &[&["--backend auto|tmux|headless  What it would be with this one", JSON]],
    ),
    command("orch backends", "", "What there is", ONLY_JSON),
    command(
        "import",
        "",
        "Take over bots from a folder, without secrets",
        &[&[
            "--source <dir>  The folder (~/.jeo/bots)",
            "--dry-run  Only show what it finds",
            JSON,
        ]],
    ),
];

impl Command {
    fn options(&self) -> impl Iterator<Item = (&'static str, &'static str)> {
        let all = self.options.iter().flat_map(|part| part.iter());
        all.map(|line| line.split_once("  ").unwrap_or((line, "")))
    }

    fn usage(&self) -> String {
        format!("jbs {} {}", self.path, self.args)
            .trim_end()
            .to_string()
    }

    /// The commands that this one stands for.
    fn below(&self) -> impl Iterator<Item = &'static Command> {
        let start = format!("{} ", self.path);
        let below = COMMANDS.iter().filter(move |c| c.path.starts_with(&start));
        below.filter(|c| !c.is_group())
    }

    fn is_group(&self) -> bool {
        let longer = |c: &Command| {
            c.path
                .strip_prefix(self.path)
                .is_some_and(|p| p.starts_with(' '))
        };
        COMMANDS.iter().any(longer)
    }

    /// The help of this command alone.
    fn page(&self) -> String {
        let mut page = format!("{}\n\nUSAGE:\n  {}", self.about, self.usage());
        if self.options().next().is_some() {
            page += " [options]\n\nOPTIONS:";
        }
        for (option, about) in self.options() {
            // As wide as most of them; a longer one pushes its text to the right.
            let start = format!("\n  {option:<25}  ");
            page += &wrapped(&start, 29, about.split(' '));
        }
        page
    }

    /// The help of a group: each command with all its options.
    fn overview(&self) -> String {
        let mut page = format!("{}\n\nCOMMANDS:", self.about);
        for command in self.below() {
            let usage = command.usage();
            let needed: Vec<&str> = usage.split(' ').collect();
            let more = command.options().map(|(option, _)| option);
            let more = more.filter(|o| !o.split(' ').any(|flag| needed.contains(&flag)));
            let more: Vec<String> = more.map(|option| format!("[{option}]")).collect();
            let parts = [&usage].into_iter().chain(&more).map(String::as_str);
            page += &wrapped("\n  ", 8, parts);
            page += &format!("\n      {}", command.about);
        }
        let first = self.below().next().map_or(self.path, |c| c.path);
        page + &format!("\n\nWhat the options mean: jbs {first} --help")
    }
}

/// `parts` behind `start`, in lines of about 100 characters. The next lines stand `indent` in.
fn wrapped<'a>(start: &str, indent: usize, parts: impl Iterator<Item = &'a str>) -> String {
    let mut text = start.to_string();
    let mut width = start.len();
    for (number, part) in parts.enumerate() {
        if number > 0 && width + part.len() > 99 {
            text += &format!("\n{}", " ".repeat(indent));
            width = indent;
        } else if number > 0 {
            text.push(' ');
            width += 1;
        }
        text += part;
        width += part.len();
    }
    text
}

/// The name of a command that also goes by `word`.
fn name(word: &str) -> &str {
    match word {
        "agents" => "auth",
        "providers" => "provider",
        "accounts" => "account",
        "new" => "create",
        "ls" => "list",
        "remove" => "rm",
        other => other,
    }
}

/// The command that the words of the owner start with: `room create` of `room create ops`.
fn find(words: &[&str]) -> Option<&'static Command> {
    let words = match words {
        ["bot", rest @ ..] if !rest.is_empty() => rest,
        _ => words,
    };
    let is_called = |c: &Command, words: &[&str]| {
        let names = c.path.split(' ').map(name);
        names.eq(words.iter().copied().map(name))
    };
    (1..=words.len().min(3))
        .rev()
        .find_map(|n| COMMANDS.iter().find(|c| is_called(c, &words[..n])))
}

/// The help for the words behind `jbs`, such as `room create --help`. `None`: there is no such
/// command.
pub(crate) fn page(args: &[String]) -> Option<String> {
    let words = args.iter().map(String::as_str);
    let words: Vec<&str> = words.take_while(|w| !is_option(w)).collect();
    if words.is_empty() {
        return Some(all());
    }
    let command = find(&words)?;
    let page = match command.path {
        "tui" => return Some(format_tui_help()),
        "mobile" => return Some(mobile::help(args).to_string()),
        "team" => return Some(team::HELP.to_string()),
        _ if command.is_group() => command.overview(),
        _ => command.page(),
    };
    Some(format!("{page}\n\nAll commands: jbs --help"))
}

/// `jbs --help`: one line for each command.
fn all() -> String {
    let mut text = format!(
        "JeoBts v{VERSION} — A team of AI bots on your computer

USAGE:
  jbs [--plain|--no-tui]    The full screen, or line by line
  jbs <command> [options]

COMMANDS:"
    );
    for command in COMMANDS.iter().filter(|c| !c.path.contains(' ')) {
        let mut about = command.about.to_string();
        let mut last = "";
        for path in command.below().map(|c| c.path) {
            let next = path.split(' ').nth(1).unwrap_or_default();
            if next != last {
                about += if last.is_empty() { ": " } else { ", " };
                about += next;
            }
            last = next;
        }
        let start = format!("\n  {:<12} ", command.path);
        text += &wrapped(&start, 15, about.split(' '));
    }
    text + "\n\nThe options of a command: jbs <command> --help\nThe version: jbs --version"
}

/// Whether this option comes with a value, for any command.
pub(crate) fn takes_value(option: &str) -> bool {
    let mut options = COMMANDS.iter().flat_map(Command::options);
    options.any(|(spec, _)| spec.split_once(' ').is_some_and(|(flag, _)| flag == option))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{has_flag, run_in};
    use jeo_bot_store::BotHome;
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    /// No command knows this one, so a parser that gets here never runs its command.
    const UNKNOWN: &str = "--zz";

    fn words(line: &str) -> Vec<String> {
        line.split(' ').map(str::to_string).collect()
    }

    /// Every option that the source text of `jbs` names anywhere.
    fn named_in_source(dir: &Path, found: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                named_in_source(&path, found);
            } else if !path.ends_with("help.rs") {
                let source = std::fs::read_to_string(&path).unwrap();
                let quoted = source.split('"').filter(|text| text.starts_with('-'));
                let name = |c: char| c.is_ascii_lowercase() || c == '-';
                found.extend(quoted.filter(|q| q.chars().all(name)).map(str::to_string));
            }
        }
        for help in ["-h", "--help", "-", "--"] {
            found.remove(help);
        }
    }

    /// The options that the parser of a command takes, and whether they come with a value.
    fn known(home: &BotHome, command: &str, all: &BTreeSet<String>) -> BTreeMap<String, bool> {
        let refused = |options: &[&str]| {
            let line = [words(command), words(&options.join(" ")), words(UNKNOWN)].concat();
            run_in(home.clone(), &line).expect_err("a parser takes an unknown option")
        };
        let mut known = BTreeMap::new();
        for option in all {
            if refused(&[option, "x"]).contains(UNKNOWN) {
                let with_value = refused(&[&format!("{option}=x")]).contains(UNKNOWN);
                known.insert(option.clone(), with_value);
            }
        }
        known
    }

    /// The options in a help page: `--name` or `--name <value>` at the start of a line.
    fn shown(page: &str) -> BTreeMap<String, bool> {
        let mut shown = BTreeMap::new();
        for line in page.lines().filter_map(|l| l.strip_prefix("  -")) {
            let line = format!("-{line}");
            for option in line.split("  ").next().unwrap().split(", ") {
                let (name, value) = option.split_once(' ').unwrap_or((option, ""));
                shown.insert(name.to_string(), !value.is_empty());
            }
        }
        shown.remove("-h");
        shown.remove("--help");
        shown
    }

    #[test]
    fn the_help_of_every_command_has_exactly_the_options_of_its_parser() {
        let id = jeo_bot_store::random_hex(6).unwrap();
        let dir = std::env::temp_dir().join(format!("jbs-help-{id}"));
        let mut all = BTreeSet::new();
        named_in_source(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        assert!(
            all.contains("--rate-limit") && all.contains("-y"),
            "{all:?}"
        );
        let check = |command: &Command| {
            let path = command.path;
            // Some open a database before they look at their options.
            let home = BotHome::new(dir.join(path.replace(' ', "-")));
            let expected = match path {
                // An agent and a key have different options.
                "login" => {
                    let mut both = known(&home, "login claude", &all);
                    both.extend(known(&home, "login openai", &all));
                    both
                }
                _ => known(&home, path, &all),
            };
            let page = page(&words(&format!("{path} --help"))).unwrap();
            assert!(page.contains(&format!("jbs {path}")), "{page}");
            assert_eq!(shown(&page), expected, "jbs {path}\n{page}");
            if path == "mobile" {
                let korean = super::page(&words("mobile --korean -h")).unwrap();
                assert_eq!(shown(&korean), expected, "{korean}");
            }
            for (option, with_value) in expected {
                assert_eq!(takes_value(&option), with_value, "jbs {path} {option}");
            }
        };
        let single = |c: &&Command| !c.is_group() && c.path != "bot";
        let commands: Vec<&Command> = COMMANDS.iter().filter(single).collect();
        std::thread::scope(|scope| {
            for part in commands.chunks(commands.len().div_ceil(8)) {
                scope.spawn(|| part.iter().for_each(|command| check(command)));
            }
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new command must be here too, not only in its `match`.
    #[test]
    fn every_command_of_the_parsers_is_listed() {
        let source = concat!(include_str!("main.rs"), include_str!("auth.rs"));
        let source = [source, include_str!("provider.rs"), include_str!("team.rs")].concat();
        let source = [&source, include_str!("evolve.rs"), include_str!("host.rs")].concat();
        let ours = COMMANDS.iter().flat_map(|c| [c.path, c.args]);
        let ours: BTreeSet<&str> = ours.flat_map(|text| text.split([' ', '|'])).collect();
        let arms = source.lines().filter_map(|line| {
            let (names, code) = line.trim().split_once(" => ")?;
            let calls = code == "{" || code.contains("handle") || code.contains("(orch, rest)");
            (calls && names.starts_with('"')).then_some(names)
        });
        let mut listed = 0;
        for arm in arms {
            let names: Vec<&str> = arm.split('"').skip(1).step_by(2).collect();
            // Commands of the chat, and words that are no command.
            let is_command = names[0].starts_with(char::is_alphabetic)
                && !["env", "stored", "help"].contains(&names[0]);
            if is_command {
                assert!(names.iter().any(|n| ours.contains(n)), "no help: {names:?}");
                listed += 1;
            }
        }
        assert!(listed > 100, "only {listed} commands found");
    }

    #[test]
    fn the_guides_name_every_option() {
        let guides = [
            include_str!("../../../docs/CLI.md"),
            include_str!("../../../docs/CLI.ko.md"),
        ];
        let options = COMMANDS.iter().flat_map(Command::options);
        for option in options.filter_map(|(option, _)| option.split(' ').next()) {
            // Only so that old scripts go on.
            if option == "--quarantine-days" {
                continue;
            }
            for guide in guides {
                let mut behind = guide.split(option).skip(1);
                let ends =
                    |rest: &str| !rest.starts_with(|c: char| c.is_ascii_lowercase() || c == '-');
                assert!(behind.any(ends), "a guide lacks {option}");
            }
        }
    }

    #[test]
    fn the_value_of_an_option_is_no_other_word() {
        // `--label` was missing in the list that this module replaced.
        let line = words("--label work --mock-reply jeo=hi codex --no-sync");
        assert_eq!(crate::positionals(&line), ["codex"]);
        assert!(!has_flag(&words("--label --json"), "--json"));
    }

    #[test]
    fn words_lead_to_the_help_of_their_command() {
        let first = |line: &str| {
            let words: Vec<String> = line.split_whitespace().map(str::to_string).collect();
            let page = page(&words).unwrap_or_default();
            let usage = page.lines().find(|l| l.starts_with("  jbs ")).unwrap_or("");
            usage.trim().to_string()
        };
        assert_eq!(
            first("room create ops --help"),
            "jbs room create <name> --members <a,b> [options]"
        );
        assert_eq!(first("bot new --help"), "jbs create <name> [options]");
        assert_eq!(first("bot -h"), "jbs bot create|list|show|edit|rm");
        assert_eq!(first("remove jeo -h"), "jbs rm <bot> [options]");
        assert_eq!(
            first("schedule rm x -h"),
            "jbs schedule remove <id> [options]"
        );
        assert_eq!(
            first("accounts remove -h"),
            "jbs account rm --agent <agent> --account <name> --confirm-owner [options]"
        );
        assert_eq!(
            first("room"),
            "jbs room create <name> --members <a,b> [--max-hops <n>] [--max-turns <n>] [--json]"
        );
        assert_eq!(
            first("evolve skill -h"),
            "jbs evolve skill list [bot] [--bot <bot>] [--json]"
        );
        assert_eq!(first("team add nubi -h"), "jbs team add <bot>... [options]");
        assert!(first("team dance -h").starts_with("jbs team [status]"));
        assert_eq!(first("nonsense -h"), "");
        assert_eq!(
            first(""),
            "jbs [--plain|--no-tui]    The full screen, or line by line"
        );
        for command in COMMANDS.iter().filter(|c| c.path != "tui") {
            let page = page(&words(command.path)).unwrap();
            let long = page.lines().find(|l| l.chars().count() > 101);
            assert_eq!(long, None, "{page}");
        }
    }
}
