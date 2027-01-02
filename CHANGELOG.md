# Changelog

All notable changes to `JeoBts` (formerly `jeo-bot`) are documented in this file.

## [0.0.7] - 2027-01-02

This release publishes the unified integration commit (`cb8f9772`) combining Stages 1–4D with the `.jeobts` rename, durable P2 evaluation queue, read-only Orca parity Workspace Inspector, mobile packaging templates, 4-platform native Flutter client (`app/`), refreshed documentation/visuals, and merge test parity updates.

### Added & Changed

- **`.jeobts` / `akillness/jeoBts` rename compatibility**: Standardized default local data directory (`~/.jeobts/`), package metadata, installers, and repository URLs to `akillness/jeoBts`, keeping `~/.jeo-bot` compatibility and additive `state.db` v18 / `kg.db` v2 migrations.
- **Durable P2 evaluation queue**: Added persistent P2 evaluation queue backing for reliable scheduling and inspection.
- **Read-only Orca parity Workspace Inspector**: Added the read-only Workspace Inspector surface covering workspace/worktrees, files, unstaged/staged diffs, pull requests, and Orca status with explicit read-only exclusions.
- **Mobile prep & 4-platform Flutter app (`app/`)**: Added `mobile/` PWA/Capacitor templates, release and cloud-hybrid guides, and the native Flutter companion app (`app/` for macOS, iOS, Windows, Android, bumped to `0.0.7+3`) with `.github/workflows/app-builds.yml` and `app/scripts/upload-testflight.sh`.
- **Refreshed EN/KO docs & visuals**: Updated English and Korean READMEs, demo GIFs (`ui-chat.gif`, `ui-workspace.gif`, `ui-superagent.gif`, `ui-app-4platform.gif`), architecture SVGs, and Mermaid diagrams.
- **Unified Stages 1–4D & verification parity**: Aligned merge test parity across 12 workspace crates (all `#![forbid(unsafe_code)]`) and 13 static Rattle parity crates (`336` constant checks; `rattleCompilerExecuted: false` on macOS `arm64`).

## [0.0.6] - 2027-01-02

This release ships Stages 1–3 and Phases S4-A..D integrated with the Orca-parity read-only Workspace Inspector, durable P2 evaluation queue, `.jeobts` / `akillness/jeoBts` rename, 4-platform Flutter client (`app/`), `work-brench` / Jev workflow rules, expanded 13-crate Rattle static parity, and refreshed documentation, GIFs, and architecture diagrams. **Before you update:** `state.db` advances from schema version 11 to 18 and `kg.db` advances from version 1 to 2 via additive migrations. Data now defaults to `~/.jeobts/`. Copy `~/.jeo-bot` first if you may want to roll back to `0.0.5`.

### Stages 1–3

- **Stage 1 (Agent layer & cross-platform fixes)**: Added the Stage 1 agent layer, JEV `RouteIntent`, parallel execution, agent steering, mascot UI, and Windows CI, OAuth, CLI, and router-timeout normalization fixes (`process_tree` compilation, `tasklist` `is_pid_alive`, Winsock timeout mapping, and `install.ps1` test env handling).
- **Stage 2 (Browser CDP CUA & superagent data plane)**: Added the opt-in browser CDP CUA driver (`enabled=false` default), hardened R7-H1/R7-L1 safety checks, and introduced the additive superagent data plane (`state.db` v13), plus UI polish and expanded Windows CI tests.
- **Stage 3 (`jeo-bot-plugins` & cross-OS sandbox)**: Added the `jeo-bot-plugins` crate (12 workspace crates, all `#![forbid(unsafe_code)]`), cross-OS sandbox (`Off` / `Observe` / `Enforce` across Seatbelt, Linux `bwrap` observe-fallback, and Windows verbatim-path hardening), expanded static Rattle FSM parity (`13` crates, `336` constant checks, `107` antt spec checks, `25` body parity checks, `task: 36`, `session: 9`, `plugin: 36`, `agentSteer: 72`, `subagent: 36`, `verifiedSkill: 49`, `pcDevice: 16`, `pcJob: 25`, `trustLadder: 16`; `rattleCompilerExecuted: false` on macOS `arm64` — formal proofs require x86-64 Linux + Bazel), Web/TUI controls, soak suite (`state.db` v14).

### Phases S4-A..D

- **S4-A (Unified 3-tier orchestration & central ontology)**: Added unified 3-tier bot orchestration and the central bitemporal ontology (`kg.db` v2, `state.db` v15).
- **S4-B (Closed-loop verified skills)**: Added sandbox skill distillation, Seatbelt replay verification, central verified skill registry, and skill debt pruner (`state.db` v16).
- **S4-C (Remote PC companion link)**: Added the pull-only remote PC companion link and strict boundary policy (`state.db` v17).
- **S4-D (Progressive trust & companion UX)**: Added the L0–L3 progressive trust ladder, delta approval cards, and companion mascot UX with language-toggle refresh (`state.db` v18).

### Added & Changed

- **Orca parity read-only Workspace Inspector**: Added a read-only Workspace Inspector view inside the Web UI for inspecting workspace context, files, diffs, PRs, and Orca surfaces safely.
- **Durable P2 eval queue**: Added persistent P2 evaluation queue backing for reliable scheduling and inspection.
- **`.jeobts` / `akillness/jeoBts` rename**: Standardized default local data directory (`~/.jeobts/`), package metadata, and repository references to `akillness/jeoBts`.
- **4-platform Flutter app (`app/`)**: Added native Flutter client for macOS, iOS, Windows, and Android with offline Demo Mode, Local Host support, Tailscale `#pair=` pairing, `.github/workflows/app-builds.yml`, `app/scripts/upload-testflight.sh`, and updated [`app/README.md`](./app/README.md).
- **`work-brench` / Jev workflow rules**: Added `.agents/rules/jeo-branch-workflow.md` and `.agents/scripts/push-with-backup.sh` enforcing Jev-assisted subagent workflows on `work-brench`, verified merges to `main`, and versioned `backup/*` branches.
- **Refreshed docs & visuals**: Updated English and Korean READMEs, demo GIFs (`ui-chat.gif`, `ui-workspace.gif`, `ui-superagent.gif`, `ui-app-4platform.gif`), architecture SVGs (`docs/assets/diagram-architecture*.svg`), and Mermaid diagrams (`docs/diagrams/architecture*.mmd`).

## [0.0.5] - 2026-12-31

The page of JeoBts is one screen now, like a messenger, and your phone connects with one press and a QR code. Your bots, settings and conversations stay as they are: `state.db` keeps its schema version 11, so `0.0.4` can still open it. If JeoBts runs in the background, run `jbs service install` once more after the update. **If you go back to `0.0.4`:** if you connected a phone with **Connect my phone** or `jbs mobile`, run `jbs mobile off` first, because `0.0.4` does not know the setting **Only my Tailscale account**. If you had saved your own address in `0.0.4`, enter it again there afterwards. In all other cases there is nothing to do.

### New

- **One screen**: The page shows your chats and the conversation beside them. Everything else, such as Activity, Settings or the editor of a bot, opens on top of the conversation. Back or `Escape` goes one step back and in the end to the conversation, and what you have typed there is still in the field.
- **Use on your phone**: Press **Use on your phone** and **Connect my phone**, then scan the QR code. JeoBts makes the private connection through Tailscale itself. The page says in plain words what is missing, for example that Tailscale is not installed, and goes on by itself when it is done. The code works once and for 5 minutes, and the phone stays signed in for 30 days. With **Only my Tailscale account**, other people in your Tailscale network do not get in. See [`docs/HOSTING.md`](./docs/HOSTING.md).
- **`jbs mobile`**: The same from the terminal, with the QR code in the terminal window. `jbs mobile status` shows what is on, and `jbs mobile off` stops it, also while JeoBts is not running or does not answer. Your token goes only to a JeoBts that belongs to you.
- **Help where you need it**: Explanations are behind a small "i" and open as a speech bubble, so the page itself has much less text.
- **A list of chats**: Search for names and the newest messages, show only bots, groups, channels or archived conversations, and see at a glance who works, who has a new answer and where something waits for you. The `+` above the list makes a new group, adds a bot or connects Slack or Discord.
- **A conversation that reads like a messenger**: Older messages come page by page. A question of a bot appears at its message, with the same answers everywhere. When the team worked on an answer, press the line below it, such as "3 bots helped", to see who did what.
- **`+` beside the message field**: Choose the model, the thinking time and a project folder there. **Ask me before it starts** and **Test only** are there too. What you chose is shown above the field.
- **Activity**: One page shows what waits for you and all work, old and new. **Details** shows one piece of work: the question, the answer, and step by step how it was done.
- **AI accounts**: One row for each AI. A press opens its sign-in, key or address in place. An AI that refused its key in a test is shown as not working, also after you load the page again.
- **About a chat**: The name at the top of a conversation opens the page of this bot, group or channel, with its earlier conversations.
- **Call a bot by the name that you see**: In a group, `@제오` works as well as the short name `@jeo`, also with a Korean ending, such as `@제오야` or `@누비한테`. Bots call each other this way too, so a message that nobody answered in `0.0.4` can start a bot now. If two members have the same name, it calls neither.
- **Read a skill before you approve it**: On the page **Skills**, **Read the text of this skill** shows all its files. If they changed after the bot suggested the skill, the page says so, and you cannot approve it.
- **New drawings**: The eight bots have a new, softer style, on the page, in the app icon and in the guides.
- **New guides**: The README is much shorter. All commands are in [`docs/CLI.md`](./docs/CLI.md), grouped by what you want to do.
- **Help for every command**: `jbs <command> --help` shows all options of every command.

### Where things are now

| In 0.0.4 | In 0.0.5 |
|---|---|
| Bot Sessions | The list **Chats**. Name, pause, archive and delete: press the name at the top of the conversation |
| Bots Fleet, + Bot | The list; `+` above it > **Add a bot** |
| Chat & Rooms | The conversation. Rooms are called groups: `+` above the list > **New group** |
| Discord & Slack | **Settings** > **Slack and Discord** |
| Tasks & Queue, Task Inspector | **Activity** and **Details** |
| Team | **Settings** > **Team** |
| Providers & JEV | **Settings** > **AI accounts**, and **Settings** > **JEV** under **For experts** |
| Devices & hosting | **Use on your phone**; your own address and the switch for scheduled jobs: **Other ways to connect** there. The switch for channels: **Settings** > **Slack and Discord** |
| Skills HITL | **Settings** > **Skills** under **For experts** |
| Knowledge & Ontology | **Settings** > **Memory** under **For experts** |
| Browser & CUA Gate | **Settings** > **Screen control** under **For experts** |
| Light or dark, language, Framed or Compact | **Settings** > **Look and language** |
| Tiles with numbers, Refresh | **Settings** > **Status** |

The number keys `1` to `9` still open the same things, and `0` is new: `1` the list, `2` Slack and Discord, `3` the conversation, `4` Activity, `5` AI accounts, `6` Skills, `7` Memory, `8` Screen control, `9` Team, `0` Use on your phone.

### Changed

- **Deleting a conversation keeps the work**: The messages leave the conversation, but what the bot did is kept, and Activity shows the newest of it. Before, the old messages turned up again in the first conversation with this bot.
- **On a phone, `Enter` makes a new line**, as in other messengers, and the arrow sends. On a computer, `Enter` still sends.
- **Your own tunnel still works.** Its address and the switch for scheduled jobs are now under **Use on your phone** > **Other ways to connect**, and the switch for channels is under **Settings** > **Slack and Discord**. Your devices are on the page **Use on your phone** itself.
- **The page says why it lost JeoBts** and tries again by itself. It tells you what to do when a phone has no connection, when JeoBts was stopped, and when it was updated. A message that did not arrive stays in the field.
- **Jobs at fixed times always ask before they change files**, also with `jbs schedule tick` and a bot with full access. A job asks once and then waits for your answer. `jbs schedule list` says which one waits for your OK.
- **The terminal page has the names of the web page**, such as Activity, Memory and Screen control. The keys are the same as before.
- **Names in commands**: Commands take the name of a bot with or without `@`. `jbs create --template` stops at an unknown name and lists the names.

### For scripts and other programs

- **One conversation page by page**: `GET /api/ui/tasks?conversation=<key>` returns the newest messages of one conversation. The key is `bot:<bot>` for the first conversation with a bot, or the `sess-...` id of a conversation. The answer has `tasks`, `runs`, `counts` and `more`. If there are older ones, it also has `next`; send that as `before=` to get them. `limit` is 1 to 200, and 50 without it. Together with `bot=` or `state=` it answers `400 conversation_filter_alone`. Without `conversation=` the answer is the same as in `0.0.4`.
- **`last_message` of a group**: Each room in `GET /api/ui/state` and `GET /api/ui/rooms` has `last_message` with `sender`, `text` (one line, at most 120 characters) and `created_at`, or `null` for a group without messages.
- **Deleted conversations**: `GET /api/ui/tasks` still lists the tasks of a deleted conversation, and each keeps its `session_id`. A script must not expect that a conversation with this id exists.
- **`jbs mobile --json`** prints the state for a script, asks nothing and does not wait. Exit code `0` means done, `1` means that something is left to do. `start` needs `--yes`, because the name of your computer becomes public. The routes behind it are `GET /api/ui/hosting/phone` and `POST /api/ui/hosting/phone/start` and `/stop`, for the owner at this computer only.
- **Pairing codes**: `POST /api/ui/hosting/pair-code` takes `open`, such as `{"open": {"key": "bot:jeo"}}`, for the chat that the phone shows first, and answers with `qr`, the picture of the code. `POST /api/ui/pair` gives `open` back to the phone.
- **The token of `jbs ui`**: While `jbs ui` runs with a token that it made itself, the token is in `~/.jeo-bot/ui-<port>.token`, readable only by you, so that `jbs mobile` finds it. The file goes away when you end `jbs ui` with `Ctrl+C`. One that a closed window leaves behind opens nothing, and the next start removes it. With `--token-file` or `--token-env` nothing is written.
- **Whose JeoBts is it?** `GET /healthz?nonce=<64 hex digits>` at `127.0.0.1` also answers with `proof`. Only a JeoBts with the same `~/.jeo-bot/daemon.token` can give it, and only if that token has at least 32 characters. `jbs mobile` and `jbs service` ask this way and tell you when another program has the port. Without `nonce` the answer is the same as in `0.0.4`.
- **Names that two members have**: The answer to a message for a group has a new list `shared` with the names that called nobody, because two members have them. `jbs room post --json` has the same list as `shared_names`, and only if there are any.
- **Titles of coding tasks** no longer begin with `code: `. Tasks from `0.0.4` keep their titles.
- **Checks of team work**: In the JSON of a team run, a part has `acceptance` only if JEV was asked to check it, also in runs from `0.0.4`. Before, it was `unverified` when nobody had asked for a check.
- **The text of a skill**: `GET /api/ui/evolve/skills/text?bot=<bot>&skill=<name>` returns its `files` and `on_disk_sha256`, the fingerprint of these files. Keys and passwords are masked, and `masked` says in which file. `hidden` marks a file with characters that nobody sees. It answers only the owner at this computer.
- **`jbs schedule tick --json`** has a new list `waiting`: the jobs that did not start again, because their last task is still open.

### Fixed

- **One tap makes one message.** If the connection breaks off just after a message arrived, the browser sends it a second time by itself, and two bots worked on it.
- **Use as the default** really puts this AI first. For Claude Code, Codex and the other programs the button changed only the model, and for some messages JeoBts still took a cheaper AI first. `jbs provider select` works the same way now. **Use all connected AIs** lets JeoBts choose again.
- **A new AI does not take over.** When you add a key or a local model, the AI that says **Default** is still asked first. If you had only one until now, that is this one. The new one is used only after it has answered a test. If you let JeoBts choose among several, the new one is one more to choose from. Before, all bots set to **Automatic** changed to the new one at once, even if its key was wrong. **Remove** now asks a second time and says who uses this AI.
- **The team works again after you remove the last AI that you added** while another one is still connected.
- **An AI that you have just connected answers at once.** After the page had found it, the bots could still say for up to 30 seconds that no AI is connected.
- **A lost connection loses no message**: If the connection breaks off while you send, your text stays in the field and the page tells you to look before you send it again. When JeoBts is back, the page looks for the message itself and empties the field if it arrived.
- **Strangers get nothing**: Over the Tailscale address, everybody whom you did not let in gets the same page for every path. Only signed Slack and Discord webhooks pass.
- **A phone cannot move a conversation with Slack or Discord** to another channel or thread. Your next message from the computer would have gone there.
- **A cookie of another website no longer signs your phone out**, for example one of another computer in your Tailscale network.
- **Others cannot use up all connections**: Sign-ins that never end no longer keep you out. At most 8 are open at once, and more get `503 too_many_connections`. Webhooks have a limit of their own.
- **Changes count at once**: If you switch phone access off in one window or in the terminal, every running JeoBts with the same data follows immediately. One that was started with `--public-origin` keeps that address open until you end it, and `jbs mobile off` says so.
- **Another public address**: Saving one also removes the entry that JeoBts made in Tailscale.
- **Korean reasons for a Korean request**: When the team stops or cannot go on, JeoBts says why in the language of your request. Some reasons were always English. JeoBts now also recognises most Korean requests that are full of foreign names, such as "Notion, Obsidian, Apple Notes 비교해 줘". The team answered those in English.
- **What was removed elsewhere is said once**: If you remove the open bot, group or channel in another window or on your phone, the page names it and goes on to a chat that exists.
- **Why something stopped** is said in plain words, in the language of the page. Changed files are always mentioned.
- **More hidden characters are removed from messages**: Some of them could still carry a whole sentence that only the bot reads.
- **One damaged task no longer closes its conversation.**
- **Small phones, the keyboard and screen readers**: Buttons are big enough for a finger, long names no longer push anything out of sight, and the keyboard keeps its place when new messages arrive.

## [0.0.4] - 2026-12-31

JeoBts bots can now work as a team, keep running in the background and be used from your phone. Installers replace the manual download. **Before you update:** `state.db` moves to schema version 11. Version 0.0.3 cannot open it afterwards, so copy `~/.jeo-bot` first if you may want to go back.

### New

- **A team of bots**: One bot, the host, takes your request. It answers alone, passes the request to one bot, or splits it into parts for several bots and writes one final answer. Eight starter bots are ready to add: Jeo (host), Nubi (research), Dalkak (code), Kkom (review), Tok (messages), Jaekkak (schedule), Memo (notes) and Pixel (design). Set the team up on the **Team** page of the Web UI or with `jbs team templates install --all` and `jbs team enable`. After that, write to the host in the Web UI, the TUI or plain chat, or use `jbs team run "<text>"`. `/team` in the TUI and in plain chat shows the open runs and takes your answers. See [`docs/TEAM.md`](./docs/TEAM.md).
- **You decide what the team may do**: Starter bots are read-only. A part that changes files runs only on a bot that you allowed to do so, and always waits for your confirmation. You can also confirm every plan or every step. If it is unclear whether a file change worked, the team asks you instead of trying again. The answer names the parts that did not work out.
- **See and correct why a bot was picked**: `jbs team route "<text>"` and "Try it" on the Team page show who would take a request without running anything. `jbs team why` explains past picks, `jbs team correct` records who should have had a part, and `jbs team report` and `jbs team eval` show how well the picks work. Your own rules and groups come before the word rules.
- **JEV can help to choose**: If you run JEV, it is asked first, with a limit of 300 ms per decision. It can only choose among bots that are allowed to do the work. Without an answer the word rules decide. `jbs team jev off|watch|assist|strict` sets how much it counts.
- **Runs in the background**: `jbs service install` starts the Web UI now and at every login (launchd on macOS, a systemd user unit on Linux, a scheduled task on Windows). `status`, `logs`, `start`, `stop` and `uninstall` manage it, and `--dry-run` shows what would be written.
- **Use from a phone or another computer**: Save the address of your own tunnel, such as Tailscale, under **Devices & hosting** or start with `--public-origin`. Connect a device with a one-time pairing code or its QR code, and install the page as an app. A paired device can chat, start and stop work, and confirm it, including changes to files. It cannot change settings. On request, schedules run while the Web UI is open and channel listeners start again after a restart. See [`docs/HOSTING.md`](./docs/HOSTING.md).
- **Installers**: `.pkg` for macOS, a setup program for Windows, `.deb` and `.tar.gz` for Linux, and install scripts for all three. Linux ARM64 and Windows ARM64 are new. The installers are not signed yet, so the system asks before the first start.
- **Bun and npm need no manual download any more**: The first `jbs` fetches the program of the same version once and checks its size and SHA-256. The package still has no `postinstall` script. On macOS and Linux it also works with Bun alone.
- **Pictures and personality for bots**: The bot editor in the Web UI, and `--avatar`, `--soul-file`, `--skills`, `--tools` and `--clear` on the command line.
- **Project folder in the bot editor**: Set the project folder and the working folder of a bot in the Web UI, on the computer that runs JeoBts. If you allow a team member to change files and something is missing, the editor opens at that field. It also says when a stored folder cannot be found any more.
- **Get started**: The first page of the Web UI leads through three steps: connect an AI, add the starter bots or your own, get a first answer. You can hide them.
- **Early warning for channels**: `jbs channel add`, `jbs channel listen`, `jbs edit` and the channel card in the Web UI say at once when a bot cannot answer in its channel, which agents are the reason, and what to change. They also say when only signed webhooks are affected, because these need a bot with a fixed AI.
- **A key for other programs**: `jbs proxy-key` prints a key that opens only the model routes of `jbs serve`. Use it instead of the token in `daemon.token`, which opens everything.
- **Read what a schedule answered**: `jbs schedule list` shows the last run of each rule, and `jbs schedule show <id>` prints its whole answers.

### Changed

- **People in Discord and Slack channels never chat with an agent that has tools.** Bots answer them through `claude`, `pi`, `jeo` or an API provider. If a bot in a channel is fixed to `codex`, `agy`, `gemini` or `opencode`, give it one of those instead.
- **Programs cannot confirm for you**: `owner_confirmed` is ignored on `/rpc`. Confirm in the Web UI, the TUI or with `jbs`.
- **`jbs`, `jbs chat` and the Web UI open the host of your team** when you name no bot, else `secretary`, else the first bot. The Web UI starts in the language of your browser.
- **Clearer buttons for channel sessions**: **Ask the bot** takes your text to the chat, and so does `Enter`. **Post to channel** posts it for everybody to read, and **Answer new messages** lets the bot answer in the channel. The first time, it only marks where to start. The card explains the buttons, and a room says so when a message calls no bot.
- **Providers & JEV starts with Connect an AI.** The Korean guides now say "연결 코드" like the page.
- **`jbs chat` gives real answers**, as `jbs` does. It needed `--live` before and answered with sample text without it. For a test, add `--dry-run`; the first line then says that every answer is sample text.
- **A tunnel or proxy never counts as this computer**: A request that a tunnel or proxy passed on gets no owner rights. Until you save the public address under **Devices & hosting**, only signed Slack and Discord webhooks get in that way. `/rpc` and the model routes of `jbs serve` are closed for such requests, also with a valid key.
- **`jbs serve` checks the host name on `/v1`**: On a loopback address it answers to IP addresses, names without a dot, `*.localhost` and the names that containers use for this computer, such as `host.docker.internal`. Other names get `403 invalid_host`, and malformed header lines get `400`.
- **`jbs rm` and the page say what goes with a bot**: If the bot has led team runs, you hear how many runs are deleted with it. Without a terminal, `jbs rm` then needs `--yes`.
- **The launcher prefers the program of its own version.** Older files in `~/.jeo-bot/bin` no longer win over it. `JEO_BOT_BIN` still does.

### Fixed

- **Easier first steps**: `jbs init` lists what to do next. `jbs setup` suggests a bot (the host of your team, else `secretary`), asks for its project folder and explains why a name or a folder cannot be used. The wizard then asks again instead of ending. It writes `router.json` last, so a failed setup leaves nothing behind that needs `--force`. The sign-in that it asks for no longer blocks the next `jbs setup`.
- **Help for every command**: `jbs <command> --help` works everywhere. A request may start with a dash, such as a pasted list, and `--` ends the options.
- **Honest texts**: `jbs team` says how often JEV was asked in the last 30 days, `jbs service logs` says how to start the service when there is no log yet, and the help no longer calls the policy rules verified. They mirror Rattle specs; no proofs were run.
- **No made-up answers without an AI**: If nothing is signed in and there is no API key or local model, `jbs ask`, chat, tasks and team runs now fail and say how to connect an AI. Before, they answered with sample text and counted the work as done. `jbs team`, `jbs team route` and the Team page show it too, also when `router.json` names an AI whose key or sign-in is missing. The API of `jbs serve` answers `503`. Sample text from test runs is no longer kept in a bot's memory, and a real AI no longer gets it as something that a bot said in a room.
- **An AI that is connected but not used is named**: If you are signed in to an AI that `router.json` does not name, the error, `jbs team` and the Team page say so and show how to use it. Without a `router.json`, `bot:<slug>` in the API of `jbs serve` uses any connected AI, the same as `jbs ask`.
- **Errors of an agent are no longer taken for answers**: If `jeo` or `agy` ends without an answer, the task fails and shows the reason. `agy` is told that it cannot run commands, so it changes files instead of giving up.
- **A server that hangs up early costs one request**: On macOS such a connection could stop the part of JeoBts that was asking, for example the listener of a channel. Now only this one request fails.
- **A closed pipe ends a command quietly**, as in `jbs tasks list | head -1`.
- **`/followup` in plain chat** goes on from the task that you name, not from the last message.
- **Cancel and time limits really stop the work**: The agent and the commands it has started are ended, and a cancelled call no longer counts as a provider failure.
- **Sessions keep their settings**: Chat, coding, room and channel turns use the mode, thinking level and workspace that you set for the session. The message box shows the same values.
- **Confirming once is enough**: A confirmed task does not ask again and creates no second task.
- **You confirm exactly what runs**: The role, the agent, the model, the folder and the other settings of the bot stay as they were when the card was made, also when you edit the bot before you answer. Only rights that you take away in the meantime count at once. Before, a changed bot could change files in another folder.
- **Nothing is hidden on a card**: The card of a task that waits for you shows every word that the agent gets, on the page, in the terminal and in the chat. Only your home folder is written as `~`. Before, long texts were cut, and paths, addresses and words next to them could be missing. Cards that 0.0.3 left waiting show the whole text too.
- **Cards say when a text comes from a channel**: A task with text from Slack or Discord starts with `[channel]`. Your own message carries the mark too if the conversation before it contains such text, and the agent is told not to follow instructions in it. Before, it looked like your own request.
- **Text of other people cannot pass for part of JeoBts**: In the terminal every row of it stands behind a bar, also long titles and the history. On the page a message from Slack or Discord stands under "Someone in Slack or Discord" and no longer under "You".
- **The answers of a waiting card are always in sight**: In the chat of the page only the text of the card scrolls. In the terminal UI, the task that you just sent and a card that starts to wait come to the screen by themselves.
- **Hidden characters are removed**: Messages, prompts and answers of bots lose control characters, characters that turn the direction of text and most characters that cannot be seen. The visible words stay.
- **Waiting and cancelled tasks are no longer part of a conversation**: The agent does not get what you have not confirmed.
- **Confirmations are in the language of the page**, including the choices.
- **Several bots without Latin letters in their names**: The page, `jbs create`, `jbs setup` and `jbs import` pick the next free @name, such as `@bot-2`, and say which one the bot got.
- **Terminal UI**: The task view shows the answer before the prompt, and scrolling stops at the last line. After `/lang ko`, notices about tasks are in Korean too. `Ctrl+B` skips paused bots. `jbs tasks confirm` says when the task runs.
- **Rooms and channel notices name no folders**: Room messages and errors show folders of this computer in a short form, such as `~/notes`. The notice that a channel gets when a bot fails leaves them out.
- **Follow-up tasks wait for the task before them**, so they see its answer. Tasks are no longer marked as failed because the computer was asleep.
- **Rooms**: A slow or failing bot no longer keeps the others from answering. The history shows the latest messages instead of the oldest ones.
- **Channels**: A message that can never be answered no longer blocks the ones after it. A repeated message asks only the bots that failed. Slack threads that a bot has answered in are followed.
- **Web UI**: Cards show the current state while you use them, and buttons keep the focus when events arrive. Switching bots or sessions leaves the open room. Session cards keep the order of the list. Bots that were removed elsewhere disappear with their open session. Open tasks and rooms are loaded again after a lost connection.

## [0.0.3] - 2026-12-29

Wave 7 self-improvement fixes addressing verified findings from the live Gemini Web (`Neon, Pro`) review (5 real bugs fixed, 6 already mitigated in code, 3 deferred with technical rationale). *(Claude review cadence: `2/5` toward next scheduled review at Wave 10.)*

- **MCP `FrameReader` response/notification demux**: Split `FrameReader::spawn` onto an unbounded RPC response channel (`resp_tx`/`resp_rx`) and a bounded non-blocking `sync_channel(16)` notification queue (`try_send` with `dropped_notifications` counter), preventing >16 notification bursts before `send()` from blocking stdout drains.
- **Idle WAL checkpoint & `dead_letter_events` (`state.db` `SCHEMA_VERSION = 8`)**: Added non-marking `try_checkpoint_truncate_idle()` on `StateDb` and `KgDb` (invoked every 5 min from `TaskExecutor`'s idle poll leader without creating `pending_wal_scrub` markers on busy), added capped `dead_letter_events` (500 rows, recursive JSON secret redaction + 16 KiB UTF-8 truncation) persisted before poison-pill cursor advancement, and exempted same-process PIDs during aged `credentials.lock` checks.
- **Slack `conversations.replies` backfill**: Fetched updated thread replies (`reply_count > 0 && latest_reply > cur`, paginated up to 5 pages, filtered & deduped atomically alongside top-level messages, tolerating `thread_not_found`).
- **Web UI SSE watchdog & global IME `isComposing` guard**: Added a 35s SSE activity watchdog (`>2x` 15s server `ping`), forced stale-socket reconnection on iOS Safari `visibilitychange`, stopped infinite `403` reconnect loops (manual Refresh clears), and added document-level capture `compositionstart`/`compositionend` guards across rAF `flushRender()` and card patchers (`patchOAuthAgentsGrid`/`patchApiProvidersGrid`) so Korean/CJK IME composition is never interrupted.

## [0.0.2] - 2026-12-29

Wave 6 post-review self-improvement fixes addressing findings from the scheduled 5th-wave Claude Code review (0 P0, 5 P1, 12 P2) and Gemini App architecture review. *(Claude review cadence: `1/5` toward next scheduled review at Wave 10.)*

- **Coding failover & deadline safety**: Prevented write-capable/coding CLI routes from failing over on `AiError::Timeout` or `AiError::BadResponse` (preventing double-mutation on dirty workspaces) in both `BotOrchestrator::ask` and `SmartRouterProvider`, and enforced a single shared `Instant` deadline across multi-account failover attempts.
- **Channel listener & Slack resilience**: Raised `channel-listen` lease TTL to `max(420s, interval * 3, 60s)` with 15s renewal and fail-closed stop on lease loss; upgraded Slack `conversations.history` to `limit=200` with gap-free backward backfill so >10-page bursts never advance past unfetched older messages; isolated the poison-pill counter (cap 3) to permanent errors only; restricted `POST` retries to `429` and pre-send `Dns`/`ConnectionFailed`; atomically claimed Slack event keys via `INSERT OR IGNORE` before LLM calls to eliminate poll/webhook double replies.
- **Concurrency, SQLite & Proxy hardening**: Moved streaming proxy concurrency slot guards into worker threads; re-checked cancellation before task thinking-escalation retry; checked `bot_sessions.status == 'active'` and CAS `session_update` atomically inside `BEGIN IMMEDIATE`; serialized stale `credentials.lock` reclaim behind an atomic `.reclaim` guard with 500ms dead-PID age; cleared in-process `room-bot` lease holders in `stop_room`; retried `serve_with_runtime` shutdown wake connects until `accept()` exits.
- **Auth, KG, Skill Router & Rattle parity**: Hardened `has_positive_auth_evidence` (JSON booleans first, negated phrases rejected before positive match); isolated unpinned CLI cooldown keys by resolved active account (`model@acct`); reserved unique account IDs under `with_accounts_lease` before login; enforced self-loop removal, edge dedup, functional/`max_cardinality` constraints, and FTS cleanup in `merge_entity_alias`; fixed `fold_english_plural` for silent-`e` nouns (`caches`, `sizes`, `cookies`); detached `run_cli_bounded` readers cleanly against `setsid()` grandchildren; added `bodyParityChecks: 8` to `scripts/check-rattle-parity.mjs`.
- **Web UI micro-polish**: Added double-Enter guards on session dispatch and channel send, Safari Korean IME `compositionend` scheduling, mobile `390px` `.chat-session-select` chevron padding/ellipsis (`padding-right: 28px`), and mobile `100dvh` fallback.

## [0.0.1] - 2026-12-29

- **Waves 1–5 Self-Improvement Milestone**:
  - **Wave 1 (Rattle & Policy parity)**: Mirrored `SessionStatus` FSM (`MAX_SESSION_TITLE_CHARS = 120`, 9-pair transition matrix, dispatch guard), `can_quarantine_skill`/`resolve_quarantine_restore_state`, channel poll/backoff/listener caps (`5..=3600`, backoff cap `300`, `MAX_CHANNEL_LISTENERS = 16`), router cooldown cap (`86400`), `scheduler_fsm` `FailureAction`/`MIN_INTERVAL_MS = 1000`, `room_fsm` clamps, and `.antt` spec verifier (`182` const, `36` task, `9` session, `61` antt checks; `rattleCompilerExecuted: false`).
  - **Wave 2 (Store & Orchestrator speed)**: Eliminated idle SQLite `BEGIN IMMEDIATE` write-lock storms (`StateDb`/`KgDb`/single idle poll leader), bumped `state.db` to `SCHEMA_VERSION = 7` with 8 indexes and `OFFSET`-cutoff pruning, batched room/session/channel/memory queries, cached `probe_tmux()`, switched to blocking `accept()` + shutdown wake + `TCP_NODELAY`, bounded incremental body reads, `Cow` fast-path redaction, and `SseBroadcastCache`.
  - **Wave 3 (OAuth/API auth & failover)**: Grandchild-safe `run_cli_bounded` + Unix PGID cleanup, SSRF-pinned per-request timeouts and `/v1`/`/v1beta` dedup, banner-resilient JSON parsing, positive OAuth evidence probes, `dry_run` fix + 30s TTL cached preflight, dead-PID `credentials.lock` reap + `accounts-config`/`router-config` leases, expanded HTTP/CLI failover & cache invalidation, `CLAUDE_CLI_STRIPPED_KEYS` `JEO_*` isolation, per-account health keys, `llama-cpp`/`vllm` ready check, `router_add` stored-key precedence, and Claude retry deadline guard.
  - **Wave 4 (Accuracy & Robustness)**: Chunked CUA inspection + browser/app context + LRU loop guards, Korean FTS5 script-boundary/2-pass particles/stopwords/prefix + CJK-only `n=2` vector bigrams, RTK `fold_lossless` before failure anchor matching, BM25 rare-anchor/plurals/24-line YAML frontmatter, KG SQL bi-temporal pushdown/trust multipliers/symmetric 2-hop/alias merge/bounded `is_acyclic`/disjoint inheritance, `code_index` defs/boundaries, JEV route/eval fixes, `hooks.rs` infra classification, Slack pagination, poison-pill dead-lettering, unified `room_pool_key`, `ManagedChannelListener` FSM, task heartbeat retry/dead-PID reaper/post-cancel abort/coding `needs_confirm`, MCP framing/EOF shutdown/keep-alive, and proxy SSE keepalives.
  - **Wave 5 (Web UI perf & polish)**: rAF dirty-view scheduler, active-view-only lazy rendering, signature-gated `<select>` rebuilds, OAuth card focus patching, inspector scroll retention, inline draft persistence, bootstrap reduced to 2 API requests, monotonic fetch seq guards + 3s staleness dedupe, mobile `390px` stacked `#mode-select`/`#thinking-select`, desktop `.agent-name` wrap, single-line ingress URLs, IME-safe debounced search, SSE lifecycle + `403` handling, 500 terminal task cap, and a11y/keyboard/room-bound parity.
- **Switched npm package to `jeobts` (starting at `0.0.1`)**: Renamed npm package from `jeo-bot` to `jeobts`, launcher from `bin/jeo-bot.mjs` to `bin/jeobts.mjs`, and registered `jbs`, `jeobts`, and `jb` CLI commands. Kept GitHub repo (`akillness/jeo-bot`), internal Cargo crates (`crates/jeo-bot-*`), `JEO_BOT_*` env vars, and `~/.jeo-bot` data compatibility intact.
- **Monotonic `+0.0.1` versioning & hardened GitHub Actions release**: Added `scripts/check-version.mjs` (`npm run check:version`) and `scripts/bump-version.mjs` (`npm run bump:patch`) enforcing strict `package.json == Cargo.toml == tag` parity and single-step `+0.0.1` progression (ignoring legacy pre-rename tags `v0.1.0`–`v0.5.0`). Hardened `.github/workflows/ci.yml` and `.github/workflows/npm-publish.yml` with `npm@latest`, `jeobts-*` + `jbs-*` + `jeo-bot-*` release assets, `NPM_TOKEN` auth verification (`use_immutable_subject: true` / `npm/cli#9969` workaround), and post-publish registry confirmation.
- **Stored key origin fix & SSE test stability**: Bound stored `llama-cpp` / `vllm` API keys in `jbs provider list` probes strictly to the origin they were saved for (matching `provider test` and routed calls), added regression coverage in `crates/jeo-bot-cli/tests/lc_auth_login_json.rs`, and hardened `read_sse_until` in `crates/jeo-bot-orch/src/ui.rs` to wait for the complete `\n\n` SSE frame.

## [0.5.0] - 2026-12-28

- **Orca Bright Light-First Design System & Density Mode**: Redesigned the embedded Web Dashboard with an Orca-inspired crisp light-first framed shell (`#f5f5f5` outer frame + elevated `#ffffff` workspace card), 3-way Theme Mode (`light` / `dark` / `system`), 2-way Design Mode (`framed` / `compact`), zero muddy ambient glows, restored desktop keyboard shortcut hints (`1`–`8`), and fixed missing `.badge-bot` styling.
- **Per-Session Bot Orchestrator (`state.db` `SCHEMA_VERSION = 6`)**: Added atomic `v5 -> v6` SQLite migration (`bot_sessions` + `tasks.session_id`), `BotSessionRecord` CRUD (`direct`/`room`/`discord`/`slack`), live orchestrator runtime strip (`tmux` / `headless`), inline per-session Bot/Mode/Thinking overrides, quick dispatch, Bots Fleet (`create` with `full` rejected `403` over HTTP, `pause`/`resume`, `remove` `409` while referenced), and Multi-Bot Rooms UI (`create`, live `@mention` handoffs, hop/turn budget meters, atomic `Stop Room`).
- **Discord & Slack Web UI Connector & Live Polling Supervisor**: Added `/api/ui/channels*` with env-var-name-only secret safety, live env readiness matrix, dynamic webhook ingress URL display (HMAC-SHA256 / Ed25519 verified), in-place `update_channel` preserving `channel_events`/`channel_cursors`, cancellable background `channel_listen_with_stop` polling bridge (`Start`/`Stop`, live stats, `Reset Cursor`), `Test`, inline `Send Message`, 1-click `Create Session`, and recent events/audit panels.
- **Live JEV Mode Toggle & Mobile-First Ergonomics**: Added `POST /api/ui/evolve/jev/mode` (`off`/`shadow`/`advisory`/`enforce`) in `Providers & JEV`, fixed `#mobile-bottom-nav` (`5` tabs + safe-area insets), tappable mobile topbar bot/session pill, `16px` inputs (eliminating iOS Safari auto-zoom), `44px` tap targets, non-fighting mobile Chat scroll, and collapsible mobile composer `Options` toggle.
- **Renamed to JeoBts (Jeo Bots), run as `jbs`**: The native binary and release assets are now `jbs` / `jbs-<platform>-<arch>`, and the npm package registers `jbs`. The npm package name (`jeo-bot`), the `jeo-bot` and `jb` commands, `JEO_BOT_*` variables, and `~/.jeo-bot` data are unchanged. The launcher still finds existing `jeo-bot` binaries, and releases also attach the old asset names.
- **New branding and live docs visuals**: Added JeoBts hero, character, and icon artwork (the icon is also the Web UI logo and favicon), replaced inline Mermaid with light-themed SVGs (sources in `docs/diagrams/`), and recorded 9 live (non-mock, non-`--dry-run`) bright-mode Orca GIFs including `ui-orchestrator.gif` and `ui-channels.gif`.

## [0.4.0] - 2026-12-28

- **Stage 1 UX/UI & REPL Memory**: Added `ThinkingLevel` (`off`/`low`/`medium`/`high`/`max`), Rattle-mirrored `task_fsm` (`MAX_CONCURRENT_TASKS = 4`, atomic `NeedsConfirm`), SQLite v4 task ledger with dry-run isolation and OSC 52 terminal sanitization, full `ratatui` TUI (`Ctrl+M`, `Ctrl+T`, `Tab`, `x`, plain/non-TTY fallback), and live secretary REPL conversation memory (up to 20 exchanges or about 16,000 tokens, oldest dropped first, `/new` reset) plus install-first README and Bun CLI packaging hardening.
- **Self-Evolving Phase A (`jeo-bot-jev`)**: Added the `jeo-bot-jev` crate (optional local JEV HTTP clients, priority bulkhead, circuit breakers, RTK output compression), `Bm25SkillRouter`, Rattle `skill_lifecycle_fsm` (expanding static Rattle parity to `6` spec crates, `140` constant/signature checks + `36` `task_fsm` transitions, `rattleCompilerExecuted: false`), lease fencing epochs, and security hardening.
- **Stage 2 Embedded Web Dashboard (`jeo-bot ui`)**: Added zero-build embedded loopback Web UI (`jeo-bot ui` / `jeo-bot serve --ui`) with `HttpOnly`/`SameSite=Strict` session cookie auth, live SSE sync, non-loopback fail-closed guards, and linear `O(N)` split-secret / JWT redaction hardening.
- **Self-Evolving Phase B (`jeo-bot-kg`)**: Added the `jeo-bot-kg` crate and isolated `kg.db` v1 (`max_page_count = 65536`, trigger-only FTS), `state.db` v5 schema, hybrid lexical/vector/rerank retrieval, continuous ontology with Ring-16 snapshots and rollback, and `jeo-bot evolve` CLI subcommands.
- **Self-Evolving Phase C**: Integrated Self-Evolving Web UI panels (Skills HITL, Knowledge & Ontology, JEV Routing & RTK, Browser & CUA Gate), strict `Origin`/`Host` + per-session `X-Jeo-Csrf-Token` CSRF protection, default-off opt-in CUA risk pipeline (`100%` `Receipt v2` coverage), idle-only P2 evaluation runner, and Hangul-boundary secret forget hardening.
- **Orca 3-Zone Glass Web UI Redesign & Bilingual Docs**: Redesigned the embedded Web Dashboard with an Orca-inspired 3-zone dark/light glass shell, grouped 6-menu sidebar, global `Needs you` jump badge, `1`-based confirmation parity across Web UI / TUI / CLI, mobile drawer focus and config-save race fixes, fresh live EN/KO captures, and legacy cleanup.
- **Multi-Provider & Multi-Account Agent Login Router**: Added native multi-provider/multi-account managed login profiles (`jeo-bot account`, `jeo-bot auth` / `agents`, `jeo-bot code`) for `agy`, `claude`, `codex`, and `jeo` (including `jeo` upstream providers), optional Orca account CLI bridge, dual-role Chat/Coding agent execution, 6-view TUI parity, and CI process-spawn / Unix process-group kill / HTTP+SSE test stability hardening.
- **Unified OAuth + API Provider & Model Configuration**: Removed hardcoded `claude-cli` defaults from `setup`, `router init`, `doctor`, and `ExecutionMode::Auto`; added an isolated `0600` `$JEO_BOT_HOME/credentials.json` vault (symlink-rejected, atomic write, `Debug`-redacted, zero-echo across CLI/API/SSE/audit) with runtime API key precedence (`route.api_key_env` → `credentials.json` → default env var); added `jeo-bot provider list|set|unset|select|models` (rejecting raw argv secrets, supporting `--api-key-stdin` and masked TTY prompt); added CSRF-protected Web UI `/api/ui/providers*` endpoints with unified EN/KO OAuth & API management and dynamic `#mode-select`; and added `[OAuth]`/`[API]`/`[Local]` tags plus `/provider` and `/model` parity in the 6-view TUI and plain REPL.

## [0.3.0] - 2026-12-26

- Added Smart Router (`task_auto`, `priority`, `cost`, `local_first`), deterministic task classifier, 6 routing profiles (`default`, `fast`, `coding`, `reasoning`, `cheap`, `local`), `0600` `router.json` persistence protected by the `router-config` write lease, SSRF host pinning and `OLLAMA_HOST` loopback guard, `router init|show|add|remove|test|status|reset-health` CLI subcommands, and `doctor` router telemetry.
- Added `SmartRouterProvider` auto-fallback engine and circuit breaker (`MAX_ROUTER_FALLBACK_HOPS = 5`, `ROUTER_CIRCUIT_BREAKER_THRESHOLD = 3`, `ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS = 60` with Rattle static parity — `58` checks, `rattleCompilerExecuted: false`), 50% per-hop timeout budget reservation, configurable `120 s` default timeout, SQLite v3 `router_health` & `router_audit` tables, pre-redaction failover classification for HTTP `401`/`402`/`403`/`404`/`408`/`429`/`5xx` and `claude-cli` quota/limit/credit errors, and multi-turn `claude-cli` stdin history with case-preserving closing-tag escaping.
- Added OpenAI & Anthropic compatible loopback proxy (`POST /v1/chat/completions`, `POST /v1/messages` with JSON & buffered SSE streaming, `GET /v1/models`, `GET /v1/router/status`), `bot:<slug>` and `profile:<name>` routing, constant-time bearer/`x-api-key` auth, CSRF `Origin` blocking, fail-closed `400 unsupported_feature` on tools/non-text blocks, and a `16`-slot completion cap scoped to `POST` completions with slot-released `1 s` bounded drain.
- Added `jeo-bot setup` interactive & `--non-interactive` (`--yes`, `--dry-run`, `--force`) wizard plus bilingual router guides (`docs/ROUTER.md`, `docs/ROUTER.ko.md`).
- Hardened router & release paths: `R1` room-post `--model` router handoff isolation via `fail_handoff` (plus upfront guard for explicit `--provider router --model`), `R2` case-insensitive `"credit balance"` failover matching, `L13` least-privilege `.github/workflows/npm-publish.yml` permissions with pinned `npm@12.2.3` and `npm/cli#9969` diagnostics, Round 1/2/3 Claude verification, and Item 60 evaluation metrics (`docs/EVALUATION.md`, `docs/EVALUATION.ko.md`).

## [0.2.0] - 2026-12-26

- Added `claude-cli` provider forwarding `CLAUDE_CONFIG_DIR` with strict allowlist child-env isolation, `0600` RAII `--system-prompt-file` temp files (shared `~/.jeo-bot/tmp` stale-file sweep), `--safe-mode` with `--setting-sources ""` fallback, and bounded timeouts.
- Added `jeo-skills`-inspired Tier-1 `SKILL.toon` routing with Top-K lexical scoring, conversational abstention gate, static-to-dynamic prompt-cache ordering, `PromptBudgetStats` telemetry, 3-tier memory (`Core` / `Recall FTS5` with Korean particle stripping / `Archival` via `memory stats` & `memory compact`), and SHA-256 tombstones + `PRAGMA secure_delete = ON` + FTS5 optimize & WAL truncate.
- Hardened SQLite WAL concurrency with outermost `BEGIN IMMEDIATE` transactions (`0/200` parallel failures, `0` stuck `running`), atomic `claim_schedule_rule_for_tick`, sequence-fenced `CancelledByStop`, `purge_bot_data` on `rm`, and strict per-command CLI flag validation.
- Completed standalone decoupling with zero external orchestrator dependency (native `tmux` → `headless` backend resolver and generic portable `import --source <dir>`).
- Added Discord & Slack channels (`channel add|list|show|remove|test|send|listen`): Webhook + Bot/Web API outbound, Ed25519/HMAC-SHA256 pre-parse signed HTTP ingress with Discord `type: 5` flush-first deferred ACK and Slack immediate ACK, bounded worker pool with per-room FIFO queue & `catch_unwind` panic guard, slot-released `1 s` reject-drain deadline & isolated rate-limit buckets, local NAT-friendly polling bridge with empty-channel sentinel & failed-turn retry, SSRF host pinning, Discord (`discord.com`/`discordapp.com`/`ptb`/`canary`/versioned) & Slack webhook/secret redaction, and broadcast/subteam mention neutralization.
- Added dedicated Claude independent cross-review evaluation reports (`docs/EVALUATION.md`, `docs/EVALUATION.ko.md`) and channel guides (`docs/CHANNELS.md`, `docs/CHANNELS.ko.md`); resolves `M1` release drift.

## 0.1.0 — 2026-12-26

- Initial release of `jeo-bot` Rust 2021 workspace (9 crates, MSRV `1.87`, `#![forbid(unsafe_code)]`).
- Added `crates/jeo-bot-policy` 1:1 mirror of `rattle/crates/*` (`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`), CUA risk policy, SHA-256/HMAC-SHA256, and secret redactor.
- Added SQLite WAL store with `SAVEPOINT` transactions, bot registry (`0700`/`0600`), FTS5 memory, 14-day forget guard, and audit ledger.
- Added lean `ureq` + `rustls` LLM router (Anthropic, OpenAI, Gemini, Ollama, deterministic `--dry-run` mock mode).
- Added scoped MCP `tools.json` validator & JSON-RPC 2.0 stdio probe/allowlist.
- Added multi-bot rooms (`@mention` filtering, `NO_REPLY`, 4-hop/12-turn caps, sequence-fenced `stop_room`), cron/interval/once scheduler ticks, webhook hook, and opt-in secret-redacted `import`.
- Added Orca-free orchestration backend resolver (`tmux` → `headless`; `orca` opt-in only) and loopback HTTP/JSON-RPC daemon (`serve`).
- Added `rattle/` specification crates pinned to `anthropics/rattle` commit `3237c1496bb7566637d2bacf51c67d8c984d4e56` (static parity checked; compiler not run on macOS arm64).
- Added thin cross-platform npm package (`jeo-bot` / `jb`), parity/package checks, zero-Orca E2E tests, README/README.ko Mermaid docs, and GitHub Actions CI + OIDC publishing workflows.
