# Commands of JeoBts (`jbs`)

[English](./CLI.md) · [한국어](./CLI.ko.md)

Everything that JeoBts can do in the terminal, sorted by task. For the page in the browser you need only `jbs ui`.

![In the terminal: the starter team is installed and switched on, a request is tried with a dry run, and the state of phone access is shown](./assets/cli-workflow.gif)

- [Good to know](#good-to-know)
- [First start in the terminal](#first-start-in-the-terminal)
- [Talk to your bots](#talk-to-your-bots)
- [Page, phone and background](#page-phone-and-background)
- [Work that runs and waits](#work-that-runs-and-waits)
- [Bots](#bots)
- [The bot team](#the-bot-team)
- [AI accounts and models](#ai-accounts-and-models)
- [Work on files](#work-on-files)
- [Groups](#groups)
- [Memory](#memory)
- [Fixed times](#fixed-times)
- [Slack and Discord](#slack-and-discord)
- [Tools from other programs (MCP)](#tools-from-other-programs-mcp)
- [Your AIs for other programs](#your-ais-for-other-programs)
- [Skills, learned facts, JEV and screen control](#skills-learned-facts-jev-and-screen-control)
- [Checks and import](#checks-and-import)
- [Install, update and uninstall](#install-update-and-uninstall)

## Good to know

- `jbs`, `jb` and `jeobts` are the same command.
- `jbs --help` lists all commands, and `jbs <command> --help` shows all options of one, such as `jbs room post --help`. This page explains more about them.
- `<bot>` is the short name of a bot, such as `jeo`. `@jeo` works too. `jbs list` shows it in the first column.
- Put a text in quotes: `jbs ask jeo "Plan my day"`. It may start with a dash, such as a pasted list. `--` ends the options.
- `--json` gives the answer in a form for scripts. Nearly all commands know it.
- `--dry-run` is a test. It asks no AI. A bot then answers with sample text that starts with `[dry-run:`, and a team run says that it was only a test.
- A command ends with exit code 0, or with 1 and a line that says what went wrong.
- Keys of an AI are never accepted as an option, because other programs on the computer could see them there.
- Your data is in `~/.jeo-bot`. With `JEO_BOT_HOME` you choose another folder.

## First start in the terminal

```bash
jbs login                            # connect an AI: choose one from the list
jbs team templates install --all     # add the eight starter bots; Jeo leads them
jbs team enable                      # switch the team on
jbs                                  # write to Jeo
```

If you want only one bot, use `jbs setup` instead of the two lines about the team. It finds the AIs that are ready, asks a few questions and creates the bot `secretary`. The examples below use this bot, but any other works too.

| Command | What it does |
|---|---|
| `jbs setup` | Asks for the order of your AIs, the thinking time, a bot and, if you like, a channel. `Enter` takes what it suggests |
| `jbs setup --yes --default-bot secretary` | The same without questions |
| `jbs setup --dry-run` | Shows what it finds and writes nothing |
| `jbs init` | Creates only the folder `~/.jeo-bot` and lists the next steps |
| `jbs doctor` | Checks the folder, the database, sign-ins, keys and rules |

Options of `jbs setup`: `--strategy task_auto|priority|cost|local_first`, `--providers <a,b>`, `--thinking <level>`, `--default-bot <name>`, `--workspace <dir>`, `--force`, `--dry-run`, `--yes` (also `-y` or `--non-interactive`), `--skip-ollama-probe`, `--claude-config-dir <dir>`, `--json`.

- **A new bot needs a project folder.** Run `jbs setup` in it, type its path when you are asked, or add `--workspace <dir>`. Your home folder cannot be one, because it contains `~/.jeo-bot`. If a folder cannot be used, setup says why. With `--yes` it then stops and saves nothing.
- **Setup keeps an existing `router.json`.** `--force` replaces it. `jbs login` writes this file too, so sign in with `--no-sync` if you want to run setup afterwards: `jbs login claude --no-sync`.
- **Without a terminal**, in a script, setup needs `--yes` or `--dry-run`.

**"no AI is connected"**: bots do not answer before an AI is connected. Run `jbs login`. `jbs provider list` shows what is ready. If an AI is connected but not used, the error names the command that changes this.

## Talk to your bots

| Command | What it does |
|---|---|
| `jbs` | The full screen in the terminal: chat, tasks and more. It opens the host of your team, else `secretary`, else your first bot |
| `jbs tui --bot <bot>` | The same with another bot |
| `jbs chat --bot <bot>` | Chat line by line. `/help` lists the commands, `/new` starts over, `/quit` ends it |
| `jbs ask <bot> "<text>"` | One question, one answer |

```bash
jbs ask secretary "Summarize today's priorities" --dry-run
jbs ask secretary "Refactor this Rust error handler" --profile coding
jbs ask secretary "Hello" --provider openai --model gpt-4o-mini
jbs ask secretary "Hello" --provider claude-cli
```

These options work with `ask`, `chat` and `tui`:

| Option | Meaning |
|---|---|
| `--provider <name>` | Use this AI, for example `claude-cli`, `openai` or `ollama`. [All names](#names-of-the-ais). `router` lets JeoBts choose |
| `--agent <name>` | Use this command-line agent: `agy`, `claude`, `codex`, `jeo`, `gemini`, `opencode` or `pi` |
| `--account <name>` | Use this account of the agent |
| `--model <name>` | Use this model. Not together with `--provider router` |
| `--profile <name>` | What the router looks for: `default`, `fast`, `coding`, `reasoning`, `cheap` or `local` |
| `--thinking <level>` | `auto`, `off`, `low`, `medium`, `high` or `max` |
| `--role chat\|coding` | Answer questions, or work on files |
| `--workspace <dir>` | The folder for this conversation |
| `--skills-dir <dir>` | One more folder with skills |
| `--timeout-secs <n>` | Stop waiting after so many seconds |
| `--confirm-owner` | Say yes in advance where the bot would ask |
| `--dry-run` | Test without an AI. `--mock-reply <bot>=<text>` sets the sample answer |
| `--claude-config-dir <dir>` | Another settings folder for `claude` |

Where a section below says **options for the AI**, it means only these: `--provider`, `--profile`, `--model`, `--timeout-secs`, `--skills-dir`, `--claude-config-dir` and `--mock-reply`.

`tui` and `chat` also know `--plain` (line by line, without the full screen; `--no-tui` is the same) and `--live` (real answers, which is the default). Without a terminal, `jbs` chats line by line by itself.

The thinking level comes from the command or the conversation first, then from the bot, then from `router.json`. The level of a bot is also the limit for levels that JeoBts or JEV choose by themselves. [`TUI.md`](./TUI.md) explains the full screen with its keys and commands.

## Page, phone and background

| Command | What it does |
|---|---|
| `jbs ui` | Starts the page at `http://127.0.0.1:4789/` and prints a token to sign in |
| `jbs mobile` | Switches phone access on and shows a QR code |
| `jbs mobile status` | Says whether it is on, at which address, and which devices use it |
| `jbs mobile off` | Shuts the phones out, also while JeoBts is not running or does not answer |
| `jbs service install` | Starts the page in the background now and at every login |
| `jbs service status`, `start`, `stop`, `uninstall` | Look after the background service |
| `jbs service logs [--lines <n>]` | The last lines of its log |

`jbs ui` makes a new token at every start and stops when you close its terminal window.

| Option of `jbs ui` | Meaning |
|---|---|
| `--port <n>`, `--host <address>` | Where the page is. Default: port 4789 on 127.0.0.1 |
| `--bot <bot>` | The bot for [requests of other programs](./WEB_UI.md#rest-api) that name no bot |
| `--token-file <path>`, `--token-env <VAR>` | Use your own token, from a file that only you can read or from an environment variable |
| `--public-origin https://<host>` | The public address of your own tunnel |
| `--dry-run` | Test mode: every answer is sample text |
| `--no-executor` | Show the work, but run nothing |
| `--rate-limit <n>` | Requests per minute. Default: 120 |
| `--allow-non-loopback` | Needed when `--host` lets other computers in. A tunnel is the better way |

```bash
export JEO_BOT_UI_TOKEN="$(openssl rand -hex 24)"
jbs ui --bot secretary --token-env JEO_BOT_UI_TOKEN
```

**`jbs mobile`** needs Tailscale on this computer and on the phone, with the same account, and a running JeoBts.

| Option of `jbs mobile` | Meaning |
|---|---|
| `--yes` | Agree that the name of this computer goes into the public list of secure websites. Needed where nobody can answer the question |
| `--no-wait` | Show the code and end, without waiting for the phone |
| `--plain` | No colours. Some phones then read the QR code only on a dark background |
| `--korean` | Texts in Korean |
| `--json` | For scripts: the state, and after `start` also `code` and `url`. Asks nothing and does not wait |
| `--port <n>`, `--token-file <path>`, `--token-env <VAR>` | Which JeoBts to use, if it is not found without that |

Exit code 0 means done. 1 means that something is left to do, and the text says what. [`HOSTING.md`](./HOSTING.md) has all steps.

**`jbs service`** uses launchd on macOS, a systemd user unit on Linux and a scheduled task on Windows. `--port <n>` changes the port, and `--dry-run` only shows what would be written. The service has a lasting token in `~/.jeo-bot/daemon.token`.

## Work that runs and waits

What you write on the page or in the full screen (`jbs`) becomes a task, and so does each part of a team request. `jbs ask` and `jbs chat` answer directly, so they are not in this list. The terminal and the page show the same tasks. Up to 4 run at once.

| Command | What it does |
|---|---|
| `jbs tasks list` | The newest 50 tasks. `--limit <n>` changes the number, `--bot <bot>` and `--state <state>` narrow the list |
| `jbs tasks show <id>` | One task with its question, the answers you can give, the result and the steps. `--events-limit <n>` |
| `jbs tasks submit <bot> "<text>"` | Put a task into the list. It runs while `jbs` or `jbs ui` is open |
| `jbs tasks confirm <id> <answer>` | Answer a question with a number: 1 = Proceed as requested, 2 = Run read-only / dry-run instead, 3 = Cancel task |
| `jbs tasks cancel <id>` | Stop a task. `--reason <text>` |

A part of a team request that changes no files has only two answers: 1 = Proceed as requested, 2 = Cancel task. `jbs tasks show <id>` lists the answers of a task with their numbers.

The states are `queued`, `running`, `needs_confirm`, `done`, `failed` and `cancelled`. `jbs tasks submit` also knows `--require-confirm` (ask me before it starts), `--title <text>`, `--followup <id>` (go on from this task), `--thinking <level>`, `--provider`, `--profile`, `--model`, `--skills-dir`, `--timeout-secs`, `--claude-config-dir`, `--mock-reply` and `--dry-run`.

```bash
jbs tasks submit secretary "Summarize the release notes" --thinking high --require-confirm
jbs tasks list
jbs tasks confirm <id> 1    # the number from the list, then your answer
```

## Bots

| Command | What it does |
|---|---|
| `jbs list` | All bots |
| `jbs create <name>` | A new bot. It can only read, and its project folder is the current folder |
| `jbs show <bot>` | Its settings |
| `jbs edit <bot> [options]` | Change them. `--pause` and `--resume` stop and wake the bot |
| `jbs rm <bot>` | Remove it. If it has led team runs, they and their answers go with it, so `jbs` asks first. `--yes` skips the question |

`jbs bot create`, `jbs bot list` and so on do the same.

| Option of `create` and `edit` | Meaning |
|---|---|
| `--name <name>`, `--description <text>` | What you see in the list |
| `--slug <short-name>` | Only `create`. Otherwise it is made from the name. Names without Latin letters get `bot`, `bot-2` and so on |
| `--access <mode>` | `readonly` (only reads), `worktree-write` (may change files in its folder) or `full` |
| `--workspace <dir>` | The folder where it reads |
| `--coding-workspace <dir>` | The folder where it may change files |
| `--provider`, `--agent`, `--account`, `--model`, `--thinking`, `--role` | The AI of this bot, as [above](#talk-to-your-bots). `--orca-account <name>` names an account in Orca |
| `--avatar <name>` | Its picture: `jeo`, `nubi`, `dalkak`, `kkom`, `tok`, `jaekkak`, `memo` or `pixel` |
| `--soul-file <path>` | Its personality, from a text file |
| `--template <name>` | Only `create`. A ready-made personality: `secretary`, `coding-reviewer`, `release-ops`, `research-analyst` or `triage-assistant` |
| `--tools <a,b>` | Which of the tools `read`, `find`, `search`, `ls` and `jeox` it may use |
| `--skills <a,b>`, `--skills-dir <dir>` | Which skills it may use, and where more of them are |
| `--allow-mcp` | A bot that only reads may use its [tools from other programs](#tools-from-other-programs-mcp) |
| `--clear <what>` | Only `edit`. Back to the default: `avatar`, `tools`, `skills`, `skills-dirs`, `provider`, `agent` or `role` |

```bash
jbs create Reviewer --workspace ~/my-project --avatar kkom
jbs edit reviewer --thinking high --description "Reads changes before I send them"
```

**Be careful with `--access full`.** A coding bot with full access does not ask before it changes files in its own coding folder when you give it work in the terminal. In the browser, in the team, in channels and in [jobs at fixed times](#fixed-times) it still asks.

Each bot has a folder `~/.jeo-bot/bots/<bot>/` with `SOUL.md` (its personality), `MEMORY.md` (what it always remembers), `skills/` and `bot.json` (its settings).

## The bot team

```bash
jbs team templates install --all
jbs team enable
jbs team run "Help us move to a new notes app:
1. Compare three note apps for a small team
2. Plan the switch for next week
3. Write a friendly email to the team about it" --dry-run
```

`--dry-run` shows who gets which part:

```text
  1. Compare three note apps for a small team - Nubi (@nubi): done
  2. Plan the switch for next week - Jaekkak (@jaekkak): done
  3. Write a friendly email to the team about it - Tok (@tok): done
```

Leave it out for the real work. After that you can simply write to Jeo, for example with `jbs chat --bot jeo`.

| Command | What it does |
|---|---|
| `jbs team` | Members, what they can do now, and open runs |
| `jbs team enable`, `disable` | Switch the team on or off |
| `jbs team host <bot>` | Choose the bot that leads. `none` takes it away |
| `jbs team add <bot>...` | Add bots, or change their part in the team |
| `jbs team remove <bot>...` | Take bots off the team. The bots stay |
| `jbs team templates` | The starter bots. `install <id>...` or `install --all` adds them, `--korean` with Korean names |
| `jbs team jev off\|watch\|assist\|strict` | How much [JEV](./SELF_EVOLVING.md) counts |
| `jbs team route "<text>"` | Shows who would take a request. Nothing runs |
| `jbs team run "<text>"` | Gives the request to the team. `--dry-run`, `--no-wait`, `--session <id>` |
| `jbs team runs [--limit <n>]` | The newest runs |
| `jbs team show <run>` | One run. `--full` shows whole answers, `--wait` keeps working on it |
| `jbs team why <run> [part]` | Why each bot was picked |
| `jbs team approve <run>` | Say yes to a plan. `--wait` works on it at once |
| `jbs team resolve <run> <part> done\|retry\|stop` | Decide about a part that needs you. `--wait` goes on at once |
| `jbs team cancel <run>` | Stop a run. `--reason <text>` |
| `jbs team correct <run> <part> <bot>` | Say who should have had a part, so that you find it in the report |
| `jbs team report` | How well the picks have worked |
| `jbs team eval` | Tries a list of sample requests. `--file <tsv>` takes your own list, `--jev` asks JEV too |

Options of `jbs team add`: `--title <text>`, `--skills <a,b>`, `--use-when <text>`, `--avoid-when <text>`, `--priority <0-10>`, `--max-parallel <1-3>`, `--mode <mode>`, `--allow-coding` or `--no-coding`, `--on` or `--off`. [`TEAM.md`](./TEAM.md) explains them.

## AI accounts and models

### Names of the AIs

| Kind | Names | What you need |
|---|---|---|
| A program you are signed in to | `agy-cli`, `claude-cli`, `codex-cli`, `jeo-cli`, `gemini-cli`, `pi-cli`, `opencode-cli` (only for work on files) | `jbs login <agent>` |
| Online service with a key | `openai`, `anthropic`, `gemini`, `openrouter` | A key |
| Model on your computer or your own server | `ollama`, `llama-cpp`, `vllm` | A running server |
| `router` | Takes one of the above, and the next one if it fails | `jbs setup`, `jbs login` or `jbs router init` |
| `mock` | Sample text without an AI | Nothing |

The addresses of local servers come from `OLLAMA_HOST` (only this computer), `LLAMA_CPP_BASE_URL` and `VLLM_BASE_URL`, or from `--base-url`. `llama-cpp` and `vllm` also take public `https://` addresses.

### Sign in and keys

| Command | What it does |
|---|---|
| `jbs login` | Choose an AI from a list and connect it |
| `jbs login <name>` | Connect this one: `agy`, `claude`, `codex`, `jeo`, `gemini-cli`, `opencode`, `pi`, `openai`, `anthropic`, `gemini`, `openrouter`, `ollama`, `llama-cpp` or `vllm`. `gemini` is the key, `gemini-cli` the program. For a program it knows the options of `jbs auth login`, for a key those of `jbs provider set` |
| `jbs logout <name>` | Sign out, or remove the key |
| `jbs provider list` | All AIs and whether they are ready |
| `jbs provider models [name]` | Models that can be used. `--all` shows the locked ones too |
| `jbs provider test <name>` | Tries the connection. `--timeout-ms <n>` |
| `jbs provider set <name>` | Set a key, a model or an address: `--api-key-stdin`, `--api-key-env <VAR>`, `--local`, `--model <name>`, `--base-url <url>` |
| `jbs provider unset <name>` | Remove them |
| `jbs provider select <name>` | Use this AI first, with `--model <name>` if you like. With `--bot <bot>` only for this bot |

JeoBts asks each program with its own command whether you are signed in. It never reads tokens or private files of other programs.

```bash
# A key: typed without being shown, from a variable, or from another command
jbs provider set openai --model gpt-4.1 --sync-router
jbs provider set anthropic --api-key-env ANTHROPIC_API_KEY --sync-router
printf '%s\n' "$OPENAI_KEY" | jbs provider set openai --api-key-stdin --sync-router

# A model on this computer
jbs provider set ollama --model llama3.2 --base-url http://127.0.0.1:11434 --sync-router
jbs provider set llama-cpp --local --model local-model --base-url http://127.0.0.1:8080/v1 --sync-router
jbs provider set vllm --local --model default --base-url http://127.0.0.1:8000/v1 --sync-router

# Which one comes first
jbs provider select openai --model gpt-4.1
jbs provider select agy-cli --bot secretary
```

`--sync-router` puts the AI into the list that the router uses, or takes it out. `list` and `models` also know `--refresh` (ask again) and `--skip-local-probe` or `--skip-ollama-probe` (leave out the servers on this computer). `list`, `models` and `select` know `--claude-config-dir <dir>`.

Keys are stored in `~/.jeo-bot/credentials.json`, which only you can read, and are never shown again. JeoBts looks for a key in this order:

1. in the variable that the entry of the router names,
2. in `credentials.json`,
3. in the usual variable: `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY` or `GOOGLE_API_KEY`, `OPENROUTER_API_KEY`, `LLAMA_CPP_API_KEY`, `VLLM_API_KEY`.

### Agents and several accounts

`jbs auth` (also `jbs agents`) looks after the programs you sign in to, `jbs account` after several accounts of one program. Each account has a folder of its own in `~/.jeo-bot/accounts/`.

| Command | What it does |
|---|---|
| `jbs auth status` | Sign-ins and Orca accounts. `--refresh` asks again |
| `jbs auth login <agent>`, `logout <agent>` | Sign in or out. Login knows `--device-auth`, `--via-orca` and `--no-sync` |
| `jbs auth models [agent]` | Their models. `--all` shows the locked ones too, `--refresh` asks again |
| `jbs auth select --agent <agent>` | Choose its `--account`, `--model` and `--role chat\|coding\|both` |
| `jbs auth sync-router` | Put all signed-in agents into the router |
| `jbs account add --agent <agent> --label <name>` | Add an account. `--select` uses it from now on. `--device-auth`, `--no-sync`. For `jeo` also `--provider anthropic\|openai\|gemini\|antigravity\|ollama` |
| `jbs account list` | All accounts. `--agent <agent>`, `--refresh` |
| `jbs account select --agent <agent> --account <name>` | Use this one. `system` is the account of the program itself. `--model`, `--role chat\|coding\|both` |
| `jbs account rm --agent <agent> --account <name> --confirm-owner` | Remove an account and its folder |

```bash
jbs account add --agent claude --label work --select
jbs ask secretary "Summarize my priorities" --agent claude --account work
```

All `jbs auth` commands except `login` and `logout`, and `jbs account select`, also know `--claude-config-dir <dir>`.

Accounts made with `jbs account` count at once for chats and for work on files. An account that you choose with `orca account select` counts only for programs that Orca starts.

### Order of the AIs

The router tries your AIs in an order and leaves out one that fails for a while. JeoBts itself prefers none of them. The order is in `~/.jeo-bot/router.json`.

| Command | What it does |
|---|---|
| `jbs router init` | Makes the list from all AIs that are ready, or from `--providers <a,b>`. `--strategy`, `--thinking`, `--force`, `--skip-ollama-probe`, `--claude-config-dir` |
| `jbs router show` | The list |
| `jbs router add --provider <name> --model <model>` | Add an entry. `--profile`, `--priority`, `--cost free\|low\|medium\|high`, `--api-key-env`, `--base-url`, `--max-context`, `--cooldown-secs` |
| `jbs router remove --provider <name> --model <model>` | Remove it |
| `jbs router test --prompt "<text>"` | Which AI would get this text. `--profile`, `--dry-run`, `--timeout-secs` |
| `jbs router status` | Which ones can be used now, and which ones failed |
| `jbs router reset-health [--provider <name>]` | Forget the failures |

[`ROUTER.md`](./ROUTER.md) explains how it chooses.

## Work on files

```bash
jbs code "Add unit tests for the parser" --dry-run          # shows the plan
jbs code "Add unit tests for the parser" --confirm-owner    # does it
```

The agent works in the current folder, or in `--workspace <dir>`. Without `--confirm-owner` nothing is changed: `jbs` only says which agent would work where. The exception is `--bot` with a bot that has [full access](#bots), in its own coding folder. Folders with private files, such as `~/.ssh`, are refused.

Options: `--agent <agent>`, `--account <name>`, `--model <model>`, `--bot <bot>`, `--thinking <level>`, `--profile <name>`, `--timeout-secs <n>`, `--parent-task <id>`, `--claude-config-dir <dir>`, `--json`.

To let one bot do this again and again, give it the role and a folder:

```bash
jbs create coder --agent claude --role coding --access worktree-write --coding-workspace ~/my-project
```

## Groups

In a group, only the bots that are called with `@` answer: by their short name, such as `@nubi`, or by the name that you see, such as `@Nubi`. A Korean ending may follow the name directly, as in `@제오야` or `@누비한테`. If the name becomes another word, as in `@메모장`, it calls nobody. Bots call each other the same way. If two members have the same name, it calls neither of them, and `jbs` says so. Then use the short name, which belongs to one bot only. In the terminal a group is called a room.

| Command | What it does |
|---|---|
| `jbs room create <name> --members <a,b>` | A new group. `--max-hops <n>` (default 4) limits how often a message is passed on, `--max-turns <n>` (default 12) how many answers there are |
| `jbs room list` | All groups with their ids |
| `jbs room post <id> "<text>"` | Write to the group. Call a bot with `@`, or nobody answers |
| `jbs room history <id> [--limit <n>]` | The latest messages |
| `jbs room stop <id>` | Stops what is running. Later messages start again |

```bash
jbs room create ops --members secretary,reviewer
jbs room list
jbs room post <id> "Draft a checklist @secretary" --dry-run \
  --mock-reply "secretary=Please check @reviewer" --mock-reply "reviewer=NO_REPLY"
```

A bot that has nothing to add answers `NO_REPLY`, and the group shows nothing. `post` also knows `--sender <name>`, `--dry-run` and the [options for the AI](#talk-to-your-bots).

## Memory

A bot remembers in three steps: `MEMORY.md` goes with every question, stored facts are searched for each question, and old lines are kept in an archive.

| Command | What it does |
|---|---|
| `jbs memory add <bot> "<fact>"` | Store a fact. `--tags <a,b>`, `--source <name>` |
| `jbs memory list [--bot <bot>] [--limit <n>]` | Stored facts with their ids |
| `jbs memory search "<text>" [--bot <bot>] [--limit <n>]` | Search them |
| `jbs memory stats <bot>` | How much there is |
| `jbs memory compact <bot> [--keep <n>]` | Move old lines of `MEMORY.md` to the archive. Default: keep 20 |
| `jbs memory forget <id>` | Delete a fact everywhere |

What you delete with `forget` cannot be stored again for 14 days, so that a bot does not learn it once more by mistake. `jbs memory add ... --force` stores it anyway.

## Fixed times

| Command | What it does |
|---|---|
| `jbs schedule add --bot <bot> --name <name> --prompt "<text>"` | A new job, with one of the times below |
| `jbs schedule list [--bot <bot>]` | All jobs with their ids and last runs, and which one waits for your OK |
| `jbs schedule show <id> [--limit <n>]` | The answers of a job |
| `jbs schedule remove <id>` | Remove a job |
| `jbs schedule tick` | Run what is due now, once. `--dry-run` and the [options for the AI](#talk-to-your-bots) work too |

| Time | Meaning |
|---|---|
| `--cron "0 9 * * 1-5"` | Minute, hour, day, month and weekday, in **UTC**. The example is 9:00 UTC, Monday to Friday |
| `--every-ms <n>` | Again after so many milliseconds, at least 1000. One hour is `3600000` |
| `--once-at 2027-01-04T09:00:00+09:00` | Once. The time zone at the end is needed |

`jbs ui` and the background service run the jobs by themselves if you switch on **Run scheduled jobs while JeoBts is open** on the page. You find it under **Use on your phone** > **Other ways to connect**. Otherwise a job runs only when you use `jbs schedule tick`.

A bot for work on files always asks before such a job, even with full access, because nobody may be watching. `jbs schedule tick` and `jbs schedule list` then name the task that waits. Answer it on the page, or with `jbs tasks confirm <id> 1`. Until that task is over, the job does not start again.

Answers stay on this computer, and `jbs schedule show <id>` prints them. To post them too, add `--delivery slack` or `--delivery discord`, together with `--channel <name>` for a connected channel or `--webhook-env <VAR>` (also `--webhook`) for a webhook. With the other values `always`, `on_change`, `on_error` and `silent` nothing is posted.

## Slack and Discord

JeoBts stores only the names of environment variables, never the tokens or webhook addresses themselves.

| Command | What it does |
|---|---|
| `jbs channel add <name> --kind slack\|discord --bot <bot>` | Connect a channel |
| `jbs channel list`, `jbs channel show <name>` | What is connected, and which variables are missing |
| `jbs channel test <name>` | Send a test message. `--message <text>`, `--dry-run` |
| `jbs channel send <name> --message "<text>"` | Post something. `--thread-ts <id>`, `--dry-run` |
| `jbs channel listen <name>` | Answer new messages. `--once`, `--interval-secs <n>` (at least 5), `--max-polls <n>`, `--dry-run` and the [options for the AI](#talk-to-your-bots) |
| `jbs channel remove <name>` | Remove the connection |

Options of `jbs channel add`: `--channel-id <id>`, `--token-env <VAR>`, `--webhook-env <VAR>`, `--signing-secret-env <VAR>` (Slack), `--public-key-env <VAR>` (Discord), `--room <id>` (a group answers), `--allowed-channels <a,b>`, `--allowed-users <a,b>`, `--require-mention` (default) or `--no-require-mention`.

```bash
jbs channel add ops-slack --kind slack --bot secretary \
  --webhook-env SLACK_WEBHOOK_URL --token-env SLACK_BOT_TOKEN \
  --signing-secret-env SLACK_SIGNING_SECRET --channel-id C01234567
jbs channel listen ops-slack --once
```

People in a channel never chat with an agent that has tools. Bots answer them through `claude`, `pi`, `jeo` or an AI with a key. If a bot is fixed to another agent, JeoBts refuses the message and says what to change. A bot for work on files only puts a task into your list, and nothing starts until you confirm it. [`CHANNELS.md`](./CHANNELS.md) has the full setup.

## Tools from other programs (MCP)

MCP is a common way to give tools to an AI. You list the tools of a bot in `~/.jeo-bot/bots/<bot>/tools.json`:

```json
{
  "version": 1,
  "servers": {
    "notes": {
      "transport": "stdio",
      "command": "/usr/local/bin/notes-mcp",
      "args": ["--read-only"],
      "tools_allow": ["search_notes"]
    }
  }
}
```

| Command | What it does |
|---|---|
| `jbs mcp list <bot>` | The servers of a bot and whether it may use them |
| `jbs mcp check <bot>` | Checks the file |
| `jbs mcp call <bot> <server> <tool>` | Calls one tool. `--args-json '{"query": "milk"}'` passes values |

A bot that only reads may use them after `jbs edit <bot> --allow-mcp`. If a tool could change something, add `--confirm-owner` to the call. A server with `"transport": "http"` has a `url` instead of a `command`. Secrets are named as environment variables, never written into the file.

## Your AIs for other programs

`jbs serve` offers your AIs at `http://127.0.0.1:7878` like the OpenAI and the Anthropic API. It handles text only.

```bash
jbs serve
```

In another terminal:

```bash
export JEO_BOT_TOKEN="$(jbs proxy-key show)"
curl -fsS http://127.0.0.1:7878/v1/chat/completions \
  -H "Authorization: Bearer $JEO_BOT_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:coding","messages":[{"role":"user","content":"Explain Result in Rust"}]}'
```

Many programs take the address and the key from these variables:

```bash
export OPENAI_BASE_URL=http://127.0.0.1:7878/v1
export OPENAI_API_KEY="$JEO_BOT_TOKEN"
export ANTHROPIC_BASE_URL=http://127.0.0.1:7878
export ANTHROPIC_API_KEY="$JEO_BOT_TOKEN"
```

Set them only in the terminal in which the other program runs. JeoBts reads the same variables, and with these addresses it cannot use OpenAI or Anthropic itself.

| Command | What it does |
|---|---|
| `jbs serve` | Start the server. `--host`, `--port <n>`, `--rate-limit <n>` (default 60), `--public-origin`, `--allow-non-loopback`. `--token` replaces the token in `~/.jeo-bot/daemon.token`; better leave it out, because other programs on the computer can see it |
| `jbs serve --ui` | The page on the same port. It shows work but runs none, so use `jbs ui` for that |
| `jbs proxy-key` | Show the key for other programs |
| `jbs proxy-key rotate` | Make a new key. The old one stops working |

Give other programs this key, never your sign-in token. The key opens only the models, but a program that has it can use every AI and bot you have set up. Agents such as `codex` can read files on this computer while they answer, so give it only to programs that you trust.

[`ROUTER.md`](./ROUTER.md) has the settings for the OpenAI and Anthropic libraries, more examples and all limits.

## Skills, learned facts, JEV and screen control

A skill is a way of working that a bot can keep, in a file `SKILL.md` or, shorter, `SKILL.toon` (at most 1,536 bytes, preferred if it is there). For each question JeoBts picks at most 3 fitting skills with 6,144 characters together. For small talk it picks none.

| Command | What it does |
|---|---|
| `jbs evolve status [--bot <bot>]` | All of the following in one view |
| `jbs evolve skill list [--bot <bot>]` | Skills and their state |
| `jbs evolve skill approve <bot> <skill> --confirm-owner` | Let the bot use a skill |
| `jbs evolve skill quarantine <bot> <skill> [--reason <text>]` | Set it aside |
| `jbs evolve skill restore <bot> --batch <id>` | Bring back what was set aside |
| `jbs evolve skill retire <bot> <skill> --confirm-owner` | Take it out for good, 14 days after it was set aside or later |
| `jbs evolve kg stats [--bot <bot>]` | How many learned facts there are |
| `jbs evolve kg search <bot> "<text>" [--budget <n>]` | Search them |
| `jbs evolve kg ontology <bot>` | The kinds of facts and their connections |
| `jbs evolve kg rollback <bot> --version <n>` | Back to an earlier version |
| `jbs evolve kg export-turtle <bot>` | Print them in the Turtle format |
| `jbs evolve jev status [--probe]` | Is JEV on, and can it be reached |
| `jbs evolve jev shadow-report` | How often JEV and the rules agreed |
| `jbs evolve code index <bot>`, `search <bot> "<text>" [--limit <n>]` | Search the code in the folder of a bot |
| `jbs evolve cua-status [--bot <bot>] [--limit <n>]` | Screen control: is it on, and what was refused |
| `jbs evolve cua-eval <bot> --action <action>` | Try the rules for screen control on one step. Nothing is done |

`cua-eval` describes the step with `--url`, `--app`, `--bundle-id`, `--text`, `--chord`, `--page-origin`, `--form-action-origin`, `--target-fingerprint`, `--session`, `--password-input`, `--oauth-flow`, `--payment-flow`, `--secure-input`, `--probe-failed`, `--confirm-owner`, or all at once with `--input-json <json>`.

Screen control is switched off at first (`cua.enabled` in `~/.jeo-bot/jev.json`), and this version has no driver that could move a mouse or type. Only the rules are there. [`SELF_EVOLVING.md`](./SELF_EVOLVING.md) explains all of this.

## Checks and import

| Command | What it does |
|---|---|
| `jbs --version` | The version |
| `jbs doctor [--json]` | Checks the installation. `--claude-config-dir <dir>` |
| `jbs policy verify [--json]` | Runs the rules of JeoBts against test cases. It does not run the Rattle compiler and says so (`Rattle compiler executed: false`) |
| `jbs orch status`, `jbs orch backends` | How background work is started: with `tmux` if it is there, else without. `status --backend auto\|tmux\|headless` |
| `jbs import --source <dir>` | Takes over a bot from a folder with `SOUL.md`, `MEMORY.md` and `bot.json`, without secrets. Without `--source` it looks in `~/.jeo/bots`. `--dry-run` only shows what it finds |

## Install, update and uninstall

[The README](../README.md#installation) has the ways to install JeoBts.

### Update and uninstall

| Installed with | Update | Uninstall |
|---|---|---|
| macOS installer | Install the new `.pkg` over it | `sudo rm /usr/local/bin/{jbs,jb,jeobts}` and `sudo pkgutil --forget io.github.akillness.jeobts` |
| Windows installer | Run the new installer | Settings > Apps > Installed apps > JeoBts |
| `.deb` | Install the new `.deb` | `sudo apt remove jeobts` |
| `.tar.gz` | Replace the files | Delete the files |
| Script | Run the script again | Delete `jbs`, `jb` and `jeobts` in `~/.jeo-bot/bin`, and the PATH line |
| Bun | `bun remove -g jeobts`, then `bun add -g` with the URL of the new version | `bun remove -g jeobts` |
| npm | `npm install -g` with the URL of the new version | `npm uninstall -g jeobts` |

The URLs are on the [releases page](https://github.com/akillness/jeo-bot/releases). If you use the background service, run `jbs service uninstall` before you uninstall, and `jbs service install` again after an update.

None of this deletes `~/.jeo-bot`, which holds your bots, settings and memory, or `~/.jeo-bot-workspaces`, the project folders of the starter bots. With Bun or npm, each version also leaves its program in `~/.jeo-bot/bin/<version>/`. You can delete the folders of old versions.

### Which program runs

The installers and the script install the program itself. With Bun or npm, `jbs` is a small launcher that takes the first of these:

1. `JEO_BOT_BIN`, if you set it: this file and nothing else.
2. The program of its own version in `~/.jeo-bot/bin/<version>/`. If it is missing, the launcher downloads it from the GitHub release and keeps it only if size and SHA-256 are right.

With `JEO_BOT_NO_DOWNLOAD=1`, and in a source checkout, the launcher never downloads. If the program from step 2 is missing, it looks for one that you installed or built yourself: in `$JEO_BOT_HOME/bin/`, `dist/`, `~/.jeo-bot/bin/`, `target/release/` and `target/debug/`. If there is none, it stops and prints what to do. [`NPM_RELEASE.md`](./NPM_RELEASE.md#how-the-npm-launcher-finds-the-binary) lists all variables of the launcher.
