# `JeoBts` Embedded Web UI Guide

[English](./WEB_UI.md) · [한국어](./WEB_UI.ko.md)

`jbs ui` serves a zero-build web dashboard embedded directly inside the `JeoBts` binary (no external CDN, no external fonts, no Node build step). It listens on this computer only. It shares SQLite WAL `state.db` (`SCHEMA_VERSION = 11`, isolated from `kg.db` v1) with `jbs tui` and `jbs tasks`.

> **New in `0.0.4`**: the [Team page](#team-page), [bot pictures and the bot editor](#bot-pictures-and-the-bot-editor), and [Devices & hosting](#devices--hosting) with pairing codes and an installable app. The language and the first bot are now chosen for you. An older `state.db` is upgraded by itself at the first start.

## Quick Start

```bash
# Default loopback bind (127.0.0.1:4789) with CSPRNG startup token
jbs ui

# Pin an existing bot and use an explicit token env var
jbs ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# Keep the same token after every restart (the file is created if it is missing)
jbs ui --token-file ~/.jeo-bot/daemon.token

# Offline dry-run mode or read-only dashboard without TaskExecutor
jbs ui --dry-run
jbs ui --no-executor

# Also available on the daemon/proxy (default 127.0.0.1:7878) without starting a background TaskExecutor
jbs serve --ui
```

CLI signature:

```bash
jbs ui [--bot <slug>] [--host 127.0.0.1] [--port 4789] [--token-env <VAR> | --token-file <path>]
  [--public-origin https://<host>] [--dry-run] [--no-executor] [--allow-non-loopback] [--rate-limit <n>]
```

- Passing an unknown explicit `--bot <slug>` fails cleanly before binding the socket or starting `TaskExecutor`.
- To keep the Web UI running in the background and to open it on a phone, see [HOSTING.md](./HOSTING.md).
- `--token-file` needs a file that only you can read (`chmod 600`). Use either `--token-env` or `--token-file`, not both.
- Default bind is `127.0.0.1:4789`. Non-loopback binds are refused fail-closed unless **both** `--allow-non-loopback` **and** an explicit token (`>= 32` characters via `--token-env <VAR>` or `--token-file <path>`) are provided. For other devices, a tunnel with `--public-origin` is the better way.
- Without a tunnel, non-loopback binds transmit bearer tokens and the `jeo_ui_session` cookie (no `Secure` flag over local HTTP) in plaintext unless placed behind a TLS reverse proxy, and enforce exact literal `Host`/`Origin` matching fail-closed.
- `jbs serve --ui` mounts the same embedded dashboard on `serve` (default `http://127.0.0.1:7878/`, vs `http://127.0.0.1:4789/` for standalone `jbs ui`) without starting a background `TaskExecutor`, reusing the same token validation rules (`>= 16` chars loopback / `>= 32` chars non-loopback, no whitespace/control chars).
- `Ctrl+C` stops `jbs ui` in an orderly way on macOS and Linux: it finishes open requests (up to 10 seconds) and gives running tasks up to 10 seconds more. A second `Ctrl+C` ends it at once. On Windows it always ends at once.

## Language, Look and First Bot

- **Language:** the page starts in Korean if your browser is set to Korean, otherwise in English. The button `KO` / `EN` changes it, and the browser remembers your choice.
- **Look:** `Light`, `Dark` or `Auto`, and `Framed` or `Compact`, at the bottom of the sidebar.
- **First bot:** the page opens with the bot from `--bot`. Without it, it opens the host of your team, or your first bot if there is no team. The host stands first in the list and has the label "Host".
- **Get started:** the first page lists three steps: connect an AI, add the starter bots and talk to Jeo. Each has a button that takes you there, and a tick when it is done. Your own bots count as well as the starter bots, and the last step needs a real answer. The list disappears when all three are done or when you choose **Hide these steps**. Your browser remembers that. Paired devices do not see it.

## Layout & Navigation

The dashboard uses an **Orca-inspired bright light-first framed shell** (default `Light` + `Framed`; toggle `Light`/`Dark`/`Auto` and `Framed`/`Compact` in the sidebar footer, `272px` framed / `248px` compact left sidebar, collapsible slide-over drawer `< 1024px`, fixed **5-tab mobile bottom nav** `<= 768px`, `54px` top bar, and slide-over **Task Inspector** drawer):

- **Bots Switcher & Active Sessions**: interactive bot cards (`+ Bot`, `D`/`S` channel pills, pause badge, pending dot) plus quick-jump **Active Sessions** list (1 click switches directly into any Direct, Discord, Slack, or Multi-Bot Room session).
- **Grouped Feature Menus** (see [Keyboard Shortcuts](#keyboard-shortcuts)):
  - *Orchestrator*: **Bot Sessions** (`1`), **Discord & Slack** (`2`), **Chat & Rooms** (`3`), **Tasks & Queue** (`4`), **Team** (`9`)
  - *Self-Evolving & JEV*: **Providers & JEV** (`5`), **Skills HITL** (`6`), **Knowledge & Ontology** (`7`), **Browser & CUA Gate** (`8`)
- **Mobile-first (`<= 768px`)**: bottom navigation (`Sessions`, `Channels`, `Chat`, `Tasks`, `More`; **Team** and **Providers & JEV** are under `More`), tappable `@bot` topbar pill, `16px` inputs/selects (no iOS zoom), `44px` tap targets, `env(safe-area-inset-*)` padding, single-scroll Chat thread, and collapsible composer `Options` toggle.
- **Top Bar**: mobile drawer button, active view title + bot/thinking pill, global **Needs you** jump badge (task confirmations + pending skill HITL), live SSE status pill, and Refresh.
- **Safety & UX highlights**:
  - `NeedsConfirm` choice buttons show **`1`-based labels (`[1]`, `[2]`, `[3]`)** matching CLI `tasks confirm <id> 1` and TUI `/confirm`, while `POST /api/ui/tasks/<id>/confirm` continues to accept **0-based `choice_index`**. The question and its choices are shown in the language of the page. `confirm_card` in the task carries the facts (kind, bot, agent, model, folder, text from a channel or from other bots), next to the English `confirm_question`.
  - Chat composer automatically links `parent_task_id` to the latest completed turn (or explicit **Reply** target; dismiss with `×` or `/new Reset`). It skips tasks that came from a Discord or Slack channel, unless you choose **Reply** on one.
  - Ontology snapshot **Rollback** requires an inline two-step confirmation before posting.
  - Inline SVG icons are built safely via `document.createElementNS("http://www.w3.org/2000/svg", ...)` with zero `innerHTML`, zero inline `<style>`, and native `<progress>` meters.

### Keyboard Shortcuts

| Key | What it does |
|---|---|
| `1` | Bot Sessions |
| `2` | Discord & Slack |
| `3` | Chat & Rooms |
| `4` | Tasks & Queue |
| `5` | Providers & JEV |
| `6` | Skills HITL |
| `7` | Knowledge & Ontology |
| `8` | Browser & CUA Gate |
| `9` | Team |
| `Esc` | Closes the open question, Task Inspector, drawer or bot editor |
| `Enter` | Sends the message |
| `Shift+Enter` | Starts a new line in the message |

The number keys do nothing while you type in a text field, hold `Ctrl`, `Alt`, `Cmd` or `Shift`, or have a drawer, the Task Inspector or the bot editor open.

## Team Page

A team is one **host** and several other bots. You talk to the host. It hands each part of a request to the bot that fits best and writes one answer from the results. Open the page with **Team** in the sidebar or with `9`. The main settings are also available as `jbs team ...` in the terminal. [TEAM.md](./TEAM.md) explains how a team works.

![Team page: the settings and members, and "Try it" shows that Tok would take a reply to a customer](./assets/ui-team-settings.gif)

*The Team page. **Show who takes it** runs nothing.*

Changed settings count only after you choose **Save**. **Discard changes** goes back to the saved settings. If somebody else saved the team in the meantime, your edits stay on the page, and you can check them and save again.

### Start a team

1. If you have no team yet, tick the **Starter bots** you want and choose **Add the chosen bots**. This creates them at once, as read-only bots. Jeo leads, Nubi does research, Dalkak code, Kkom review, Tok messages, Jaekkak the schedule, Memo notes and Pixel design. They are normal bots, and you can change everything later. You can also use **Add one of your bots**.
2. Check the **Host**.
3. Turn on **Use the team** and choose **Save**. The team is off until you do this.
4. Write a request under **Try it** and choose **Show who takes it**.
5. Go to **Chat & Rooms**, choose the host and write as usual. A small question stays with the host. A request with several jobs, or one that fits another bot, goes to the team.

The host answers alone when you chose something special for the message: a certain model, the **Coding Agent**, **Require confirm**, or an older answer with **Reply**. Messages to other bots never go to the team.

### Main settings

| Setting | At first | Meaning |
|---|---|---|
| Use the team | Off | On: the host may bring in other bots. Off: every bot answers alone. Turning it off and saving cancels all open runs. |
| Host | None, or Jeo with the starter bots | The bot you talk to. It plans the work and writes the final answer. If it is paused, the team cannot start anything. |
| Let the host bring in the team during chat | On | Off: the team works only when you start it on this page or in the terminal. |
| JEV helps pick | On | JEV runs on this computer. If you set it up to use an online model, your request is sent there. Without an answer from JEV, word rules decide. |
| Ask me first | Only before files are changed | When the team waits for your OK. The other choices are "Before every plan starts" and "Before every single step". Changing files always needs your OK. |

### Members

Each member has a card with its picture and its state, for example Ready, Busy, Resting, Paused or Sign-in needed. A team has at most 16 members.

| Setting | At first | Meaning |
|---|---|---|
| Gets work | On | Off: the bot stays on the team but gets nothing. |
| May change files | Off | The bot may get parts that change files. You confirm each of these parts before it starts. If the bot is read-only, or its project folder is missing or cannot be found any more, the bot editor opens at that field. You can do this only on the computer that runs JeoBts. Starter bots need both; see [TEAM.md](./TEAM.md#before-files-change). |
| Good at | Suggested from its description | Words from a request that point to this bot. Type a word and press `Enter`, up to 32. |
| Job title | Empty | A short name for its role |
| Ask this bot when, Do not ask it when | Empty | One sentence each. They help the host to plan. |
| Priority (0 to 10) | 5 | Higher wins when two bots fit equally well. |
| Tasks at the same time (1 to 3) | 1 | How many parts it does at once |

**Edit bot** opens the [bot editor](#bot-pictures-and-the-bot-editor). **Remove from team** takes the bot off the team and does not delete it.

### Try it

- **Show who takes it** shows which bot would get the request and why. Nothing runs, and settings that you have not saved yet count too. "How every bot compares" shows the other bots.
- **Run with the team** starts real work with the saved settings. The team must be on.

### Runs

A run is one request that the team works on. The same card also appears in the chat with the host.

- The card shows the steps Request, JEV, Rule, Group, Bot, Parts and Answer. Parts counts the parts that are finished; it does not say that a result was checked. "not asked" under JEV means that JEV had nothing to do with it.
- **Waiting for you** with **Start this plan**: look at the plan, then start it or choose **Cancel run**.
- **Needs your OK**: a part wants to change files. Choose **See the question** to read what the bot will be told, then confirm or refuse it.
- **Needs your answer**: it is unclear whether a part worked and files may have changed, or no bot may change files right now. Look at the files, then choose **It worked**, **Try again** or **Leave it**.
- **Should have been**: tell JeoBts which bot would have been right. This changes nothing in the run. It counts in the report "How well the picks work".

The page lists the open runs and the newest ones. **Show all** lists the rest. At most 5 runs can be open. When there are more requests, the host answers alone and says so.

### Advanced

You can leave everything here as it is.

**JEV**

| Setting | At first | Meaning |
|---|---|---|
| How JEV counts | Assist | **Watch only**: JEV is asked, but its answer changes nothing. **Assist**: JEV adds points to bots that already qualify. **Strict**: a clear JEV answer decides among the bots your rules allow. Strict works like Assist until the JEV model is calibrated. |
| Lowest JEV confidence that counts | 45% | Answers below this are ignored. |

**Rules** are checked from top to bottom, and the first one that fits decides. A rule can look for words in the request, for skills, for file changes and for the language (Korean or not Korean). Everything you fill in must fit. Then choose up to four places to send the work to, in order: a bot, a group, the host or the whole team. A rule without a condition always fits, so keep it last. You can have 16 rules. Rules always win over JEV.

**Groups** give a name to bots that do the same job, so that a rule can send work to all of them. For each group you choose who gets the work: the best fit, the host's suggestion, the least busy bot, or everyone in turn. You can have 8 groups.

**Limits and planning**

| Setting | At first | Allowed |
|---|---|---|
| Who gets the work | The best fit, then the least busy | Four choices, as for groups |
| Who splits the request | The host bot writes a plan | Or: only lists are split, without a model. Then no part can change files |
| Parts per request | 5 | 1 to 8 |
| Parts at the same time | 3 | 1 to 3 |
| Extra tries per part | 1 | 0 to 2 |
| Seconds per part | 180 | 30 to 600 |
| Rest after failures in a row | 2 | 0 to 10; 0 means never |
| Seconds of rest | 120 | 10 to 1800 |
| The host writes one final answer from the parts | On | Off: you get the results of the parts |
| The host steps in when no bot can take a part | On | Off: such a part is not done |
| Bots remember what they did for the team | Off | Off keeps text from web pages and other bots out of their long-term memory. |

**Instructions** are two texts for the host: one for the plan and one for the final answer, for example "at most ten lines".

**How well the picks work** shows how often JEV and the word rules gave the same pick, and who was right in the parts that you corrected. Agreeing is not being right; only your corrections show who was right.

## Bot Pictures and the Bot Editor

Every bot can have one of eight pictures: Jeo, Nubi, Dalkak, Kkom, Tok, Jaekkak, Memo or Pixel. Without a picture, the page shows its initials.

Choose **Edit** on a bot card on the **Bot Sessions** page, or **Edit bot** on the Team page:

| Field | Meaning |
|---|---|
| Name, What it does | Shown on the cards. The team also uses the description to find the right bot. |
| Picture | One of the eight pictures, or initials |
| Personality and rules (SOUL.md) | These words go into every request to this bot. If the text contains something that looks like a password or key, you can only change it in the file. |
| Model | "Automatic" or a certain model. It applies to the next task. |
| Access | Read-only, or may change files in its project folder. JeoBts still asks you before each task that may change files. It asks once per task, not once per file. |
| Project folder for code | The folder in which the bot changes files, for example `~/projects/my-app`. If it is empty, the bot uses its working folder. |
| Working folder | The bot starts here when it chats. Some agents can read the files in it. |
| May use connected tools (MCP) while read-only | Lets a read-only bot use its connected tools |
| Tools, Skills | Default, only the ones you choose, or none |
| Extra skill folders | You can only stop using them here |

You see and change the two folders only on the computer that runs JeoBts, not on a paired device. The folder must exist. If a stored folder was renamed or its drive is not connected, the editor says so at the field. Your home folder itself, hidden folders, `~/Library`, system folders and the folder of JeoBts are refused, also when a link leads there. This is the same check as for `jbs edit <slug> --coding-workspace <folder>`. The folders of a bot with full access can only be changed in the terminal.

Full access can only be given in the terminal: `jbs edit <slug> --access full`. Be careful with it: a coding bot with full access does not ask before it changes files in its own coding folder when you give it work in the terminal. In the browser, in the team, in channels and in scheduled jobs it still asks. The picture and the personality can be set there too:

```bash
jbs edit helper --avatar memo --soul-file ./SOUL.md
jbs edit helper --clear avatar
```

If you close the editor with changes, it asks before it drops them.

## Devices & Hosting

This part is at the bottom of the **Providers & JEV** page (`5`). Here you save the public address of your tunnel, create pairing codes, see and remove your devices, and switch on scheduled jobs and channels in the background. It also shows how to install the page as an app.

Only the computer that runs JeoBts can change these settings. [HOSTING.md](./HOSTING.md) explains each step and lists what a paired device may do.

## Recordings

These recordings show the real page. In the first four and in the one from the phone, a stand-in program for the `codex` command writes the answers, not a real model, and nothing was sent to Slack.

![Bot Sessions page: a new session is created, the list is filtered by rooms, and the bots and rooms follow below](./assets/ui-orchestrator.gif)

*Bot Sessions: your chats, rooms and channel sessions as cards. Create one, filter the list, or write from the card.*

![Discord and Slack page: a Slack channel is connected, and its card says that the bot cannot answer there yet and what to do](./assets/ui-channels.gif)

*Discord & Slack: connect a channel with the names of environment variables. The card shows which variables are set, and why a bot cannot answer.*

![Chat page: a question gets an answer, a second task waits for a confirmation, and then a room with several bots opens](./assets/ui-chat.gif)

*Chat & Rooms: ask, confirm a task with **Require confirm** by pressing `[1]`, and switch to a room with several bots.*

![Tasks page: a search narrows the list, and Inspect opens the details of a task](./assets/ui-tasks.gif)

*Tasks & Queue: what waits for you comes first. Search, filter, and open **Inspect** for the details.*

<p align="center">
  <img src="./assets/ui-mobile-ko.gif" alt="JeoBts on a phone in Korean: a request in the chat with Jeo goes to three bots, and the final answer follows" width="320" />
</p>

*On a phone (`390×844`), in Korean: a request to the team, from the plan to the final answer.*

The next four are older. They were made before the Team page was added, with real signed-in agents (`agy-cli` / `claude-cli`), the local JEV gateway in `advisory` mode and real `jbs evolve cua-eval` receipts. Your menu shows one entry more, and **Providers & JEV** now starts with **Connect an AI**. The pointer dot marks clicks.

![JeoBts Skills HITL](./assets/ui-skills.gif)

*Skills HITL: real empty state (zero mock data) ready for owner-gated promotion and quarantine restore.*

![JeoBts Providers and live JEV Routing in Korean bright Orca mode](./assets/ui-jev-ko-light.gif)

*Providers & JEV (bright Orca, KO): live logged-in OAuth CLI, API/local provider cards, and live local JEV `advisory` mode switcher & telemetry.*

![JeoBts Knowledge and Ontology](./assets/ui-ontology.gif)

*Knowledge & Ontology: real `kg.db` capacity meter, invariant checks, and drift monitoring (zero mock data).*

![JeoBts Browser and CUA Gate](./assets/ui-cua.gif)

*Browser & CUA Gate: disabled by default, with real `100%` `Receipt v2` coverage (`2/2`) from `jbs evolve cua-eval` and both attempts `BLOCKED`.*

## Security Model

| Layer | Enforcement |
|---|---|
| Connection budgets | Dedicated `MAX_SSE_CONNS = 16` budget, separate from `MAX_CONNS = 32` and `MAX_PROXY_CONNS = 16`, released via RAII drop guard on disconnect, error, or panic. |
| Host, Origin & CSRF | Strict `Host` validation (DNS-rebinding protection), exact loopback `Origin` (`http://127.0.0.1:<port>`, `http://localhost:<port>`, `http://[::1]:<port>`) or the one public `https` origin that you set, `Sec-Fetch-Site` check, and constant-time per-session `X-Jeo-Csrf-Token` header verification on every mutating `POST /api/ui/*` route (except `POST /api/ui/auth` and `POST /api/ui/pair`). External/lookalike/wrong-port `Origin` and missing/mismatched CSRF return HTTP `403`. Mutating routes reject `GET` with HTTP `405`. Zero wildcard `*` CORS. |
| Public address & paired devices | Requests through the public origin reach only the Web UI, `/healthz` and the signed Slack and Discord webhooks; everything else returns `403 public_origin_forbidden`. While no public address is saved, a request that came through a tunnel or proxy gets `403 public_address_not_saved`, except for the signed webhooks. A paired device gets its own `jeo_ui_device` cookie (`HttpOnly; SameSite=Strict`, `Secure` on the public origin); SQLite keeps only the SHA-256 of its secret. Paired devices, and anybody who signs in on the public origin, may only make the changes listed in [HOSTING.md](./HOSTING.md#what-a-paired-device-may-do); all others return `403 owner_session_required`. |
| Auth & session cookie | CSPRNG token (`getrandom`) printed once on startup and never stored, or your own token from `--token-env <VAR>` or `--token-file <path>` (compared in constant time). A sign-in with the token lasts 24 hours or until `JeoBts` stops. Accepts `Authorization: Bearer <token>` (invalid `Authorization` fails closed without falling back to cookie) or the `jeo_ui_session` cookie (`HttpOnly; SameSite=Strict; Path=/`) issued by `POST /api/ui/auth` so browser `EventSource` authenticates without URL tokens. Query-string `token`, `auth`, `api_key`, `api-key`, `x-api-key`, `apikey`, `access_token`, `authorization`, `bearer`, `jeo_ui_session`, `session`, and `key` are rejected with HTTP `400`. |
| Response headers | Applied to static, UI API, UI error, and SSE responses: `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`. (Malformed transport-level requests rejected before UI routing return minimal JSON errors.) |
| Asset & payload safety | Embedded assets via `include_str!` (no external CDN/fonts/Node build), `textContent`-only DOM updates + `createElementNS` SVG icons (zero `innerHTML`/`outerHTML`/`insertAdjacentHTML`/inline JS/inline styles), ANSI / C1 / invisible & zero-width / BiDi (`is_invisible_or_bidi_char`) / OSC 52 stripping **before** `redact_secrets` (plus `redact_secrets_and_pii` on all self-evolving REST/SSE payloads while preserving exact 64-hex hash fields unless matching the active token), newline-split secret and active UI token redaction across REST and SSE, and rejection of active UI tokens before persisting config/task fields into `bot.json` or `state.db`. |

## REST API

All `/api/ui/*` routes enforce Host/Origin/CSRF checks and authentication (except `POST /api/ui/auth` and `POST /api/ui/pair`, which start a session).

| Endpoint | Purpose |
|---|---|
| `POST /api/ui/auth` | Exchanges the access token for an `HttpOnly; SameSite=Strict; Path=/` `jeo_ui_session` cookie. |
| `POST /api/ui/pair` | Exchanges a pairing code (`{code, label}`) for a `jeo_ui_device` cookie. `401` for a wrong, used or expired code, `429` after 10 attempts in a minute. |
| `POST /api/ui/logout` | Ends the session and clears its cookie. On a paired device this also removes the device. |
| `GET /api/ui/state` | Current dashboard snapshot (active bots, defaults, queue summary, runtime flags). |
| `GET /api/ui/tasks` | Lists tasks with optional `?bot=<slug>&state=<state>&limit=<n>` filters. |
| `GET /api/ui/tasks/<id>` | Fetches task detail and correlated event history. |
| `POST /api/ui/tasks` | Enqueues a new task (`201` with `task`), or starts a team run when the host takes the message to the team (`202` with `run`); honors `MAX_TASK_QUEUE_DEPTH = 64`, dry-run floor, router `--model` rejection, and confirmation risk gate. |
| `POST /api/ui/tasks/<id>/confirm` | Executes an atomic `BEGIN IMMEDIATE` confirmation choice (`choice_index` is 0-based on the REST wire; Web UI buttons, CLI `tasks confirm`, and TUI `/confirm` all display 1-based `[1]`/`[2]`/`[3]` labels). |
| `POST /api/ui/tasks/<id>/cancel` | Cancels a non-terminal task. |
| `GET /api/ui/bots/<slug>` | Everything the bot editor shows, including the personality text. The folders are included only for the owner at this computer. |
| `POST /api/ui/bots/<slug>/config` | Updates name, description, picture, personality, access, folders (`workspace`, `coding_workspace`), tools, skills, model/provider and `ThinkingLevel` (enforces router `--model` rejection and maps `#[serde(alias = "xhigh")]` to `max`). A refused folder answers `400` with `field` and `reason`. |
| `POST /api/ui/bots/<slug>/reset-chat` | Advances the process-local UI display watermark (`/new` thread cutoff; not stored in `state.db`). Requires `X-Jeo-Csrf-Token`. |
| `GET /api/ui/evolve/overview` | Aggregated self-evolving snapshot (JEV routing trace, bulkhead/circuit-breakers, RTK savings, idle P2 eval, ontology drift & ring-16 snapshots, `kg.db` vs `256 MiB`, `NeedsConfirm`/quarantined skills, CUA gate). Optional `?bot=<slug>`. |
| `POST /api/ui/evolve/jev/mode` | CSRF-protected live JEV mode toggle (`off\|shadow\|advisory\|enforce`) updating `jev.json` and emitting SSE `evolve_update`. |
| `GET /api/ui/orch` | Combined orchestrator bootstrap (`orch`, `backends`, `sessions`, `channels`, `rooms`, `ingress_paths`). |
| `POST /api/ui/bots` | Creates a bot (`readonly` or `worktree-write`; `full` over HTTP returns `403`). Without a `slug` it is made from the name, and a number is added if that one is taken (`bot`, `bot-2`). A `slug` that you sent and that is taken answers `409`; an answer about the slug has `field` and `reason`. |
| `POST /api/ui/bots/<slug>/pause` · `/remove` | Pauses/resumes or removes a bot (`409` if referenced by channels or sessions). Removing the host turns the team off. Removing a bot that has led team runs deletes those runs, even if another bot is the host now. The page says so before it asks a second time. |
| `GET\|POST /api/ui/sessions` | Lists or creates persistent `bot_sessions` (`direct\|room\|discord\|slack`). |
| `POST /api/ui/sessions/<id>/update` · `/delete` · `/dispatch` | Updates, deletes, or dispatches a prompt (`direct` task, async `room` post, or Discord/Slack `send`/`ask_and_send`/`poll_once`). A paused or archived session returns `409`. Discord/Slack actions from a paired device or the public address return `403`. |
| `GET\|POST /api/ui/channels` | Lists (with env readiness, cursor, audit, live listener state) or adds Discord/Slack channels (env-var names only). `problems` lists the bots that cannot answer there and why; it is empty when all is well. |
| `POST /api/ui/channels/<name>/update` · `/remove` · `/test` · `/send` · `/reset-cursor` | Cursor-preserving in-place update, remove, probe test, outbound send, and cursor reset. |
| `POST /api/ui/channels/<name>/listen/start` · `/listen/stop` | Starts or stops a cancellable background `channel_listen_with_stop` polling thread. |
| `GET\|POST /api/ui/rooms` · `GET /api/ui/rooms/<id>` | Lists, creates, and inspects multi-bot rooms (`room`, `messages`, `handoffs`). |
| `POST /api/ui/rooms/<id>/post` · `/stop` · `/remove` | Async per-room FIFO post (`202`), stop, which also ends the agents at work, and guarded removal (`409` if bound to a channel). |
| `GET /api/ui/team` | Team settings, members with their state, starter bots, JEV state, report and the newest runs. |
| `POST /api/ui/team/config` | Saves the team. `409` if somebody else saved it in the meantime. |
| `POST /api/ui/team/templates` | Creates starter bots and puts them on the team. |
| `POST /api/ui/team/route-preview` | Shows who would take a request. Nothing runs. |
| `POST /api/ui/team/run` | Starts a team run (`202`). |
| `GET /api/ui/team/runs/<id>` · `POST .../approve` · `POST .../cancel` | Reads, approves or cancels a run. |
| `POST /api/ui/team/runs/<id>/items/<n>/resolve` · `/worker` | Answers a question about a part, or records which bot would have been right. |
| `GET /api/ui/hosting` | Public address, devices and service state. A paired device sees only itself in the list. |
| `POST /api/ui/hosting/config` · `/pair-code` | Saves the hosting settings, or creates a pairing code. Only on the computer that runs `JeoBts`. A refused setting answers `400` with a `reason`. |
| `POST /api/ui/hosting/devices/<id>/revoke` | Removes a device. A paired device can only remove itself. |
| `GET /api/ui/evolve/jev` | JEV routing decisions, bulkhead/breaker state, `Receipt v2` audit entries, RTK compression summary, and idle-only P2 eval counters. |
| `GET /api/ui/evolve/ontology` | Ontology type/predicate/entity/edge counts, drift ratio, `drift_halted` status, invariant violations, `kg.db` size vs `256 MiB`, and ring-16 snapshots. |
| `GET /api/ui/evolve/skills` | Pending `NeedsConfirm` promotion/retirement cards (`content_sha256`, lint findings, eval metrics, grace days) and `.quarantine/` entries. |
| `GET /api/ui/evolve/cua` | Gated CUA opt-in state (`enabled = false` default), `Receipt v2` coverage (`null` when `evaluated_count = 0`), recent receipts, and denial log. Optional `?bot=<slug>&limit=<n>`. |
| `POST /api/ui/evolve/ontology/rollback` | CSRF-protected atomic ontology snapshot rollback (`{bot?, version}` with `version > 0`; `GET` returns `405`). Emits SSE `evolve_update`. |
| `POST /api/ui/evolve/skills/decision` | CSRF-protected HITL skill decision (`approve\|reject\|defer`). Requires `owner_confirmed: true` and matching `expected_content_sha256`; routed through `jeo-bot-policy::skill_lifecycle_fsm` and `jeo-bot-kg`. Emits SSE `evolve_update`. |
| `POST /api/ui/evolve/skills/restore` | CSRF-protected `.quarantine/` restore requiring `owner_confirmed: true` and matching `expected_content_sha256`. Emits SSE `evolve_update`. |
| `GET /api/ui/agents` | Sanitized `LoginRouterSnapshot` (`?refresh=1` optional) listing `agy`, `claude`, `codex`, `jeo` (+ extensible adapters), `Discovered` vs `Catalog` vs locked models, masked Orca account summaries (raw emails omitted), `orca_selection_applies_to_direct_cli: false`, safe CLI `login_hint` commands, and ready router profiles. |
| `GET /api/ui/providers` | Unified OAuth + API/local provider status (`?refresh=1` optional), returning `oauth_providers`, `api_providers` (`has_stored_key`, `auth_source`, `api_key_env`, `default_model`, `base_url`, `supports_api_key`, `supports_keyless_local`, zero raw keys), ready counts, and `router` summary. |
| `POST /api/ui/providers/configure` | CSRF-protected API/local provider configuration (`provider`, `model`, `auth_source`, optional `api_key` saved to `0600` `credentials.json` OR `api_key_env`, optional SSRF-validated `base_url`, `sync_router`). Supports `local` (keyless), `stored_key`, and `env_var` for `llama-cpp` and `vllm`. Never echoes `api_key`. |
| `POST /api/ui/providers/test` | CSRF-protected live probe/connectivity test for an API/local provider (`provider`, optional `timeout_ms`). Never echoes `api_key`. |
| `POST /api/ui/providers/remove` | CSRF-protected removal of an API/local provider entry from `credentials.json` (and optional route removal when `sync_router: true`). |
| `POST /api/ui/providers/select` | CSRF-protected selection of any ready OAuth or API/local provider + model for a specific `bot` or as the primary router route (`sync_router: true`). Preserves custom model IDs. |
| `GET /api/ui/accounts` · `POST /api/ui/accounts/select` | Lists the CLI accounts that `JeoBts` manages, or chooses the one to use. |
| `POST /api/ui/agents/refresh` | CSRF-protected re-probe of installed CLI agents, official login statuses, and discovered models. Never spawns interactive TTY logins. |
| `POST /api/ui/agents/select` | CSRF-protected selection of an Orca account and/or default model/role (`chat\|coding\|both`) in `router.json` with strict policy validation. |
| `POST /api/ui/agents/sync-router` | CSRF-protected non-destructive sync of logged-in CLI agents and models into `router.json` (`default` and `coding` profiles). |
| `POST /api/ui/code` | CSRF-protected Coding Agent runner (`bot`, `prompt`, optional `agent`, `model`, `workspace`, `thinking`, `dry_run`, `parent_task_id`). Enforces `validate_coding_workspace_path`, `ToolGate`, and `Receipt v2`; always ignores client-supplied `confirm_owner` and requires HITL confirmation (`NeedsConfirm` `[1]`/`[2]`/`[3]`) on **every** HTTP-origin non-dry-run coding run (even on `full` bots; setting `role=coding` on `full` bots over HTTP is forbidden with `403`). Raw host workspace paths are redacted in REST/SSE responses and `bot_audit_events`. |

All mutating `POST /api/ui/*` routes except `POST /api/ui/auth` and `POST /api/ui/pair` require the per-session `X-Jeo-Csrf-Token` header. Browsers get it from `POST /api/ui/auth` or `POST /api/ui/pair` and keep it in `localStorage`, so that a reload needs no new sign-in. It is worthless without the `HttpOnly` cookie. `GET /api/ui/state` returns it only to clients that send the bearer token.

## SSE Live Stream

`GET /api/ui/events` (optional validated `?bot=<slug>` query scoping `snapshot.evolve` and `evolve_update` to the selected bot; invalid slug returns `400`, unknown bot returns `404`) streams server-sent events with automatic exponential-backoff reconnection in the browser:

- Event types: `snapshot` (includes `evolve`, `orch`, `backends`, `sessions`, `channels`, `rooms`, `team`, `ingress_paths`), `task_update`, `needs_confirm`, `bot_update`, `orch_update` (sessions, channels, rooms and team), `evolve_update` (includes `bot`), `ping`.
- Switching bots in the SPA closes the prior `EventSource`, reconnects `/api/ui/events?bot=<slug>`, and ignores any `evolve_update` whose `payload.bot !== state.selectedBot`.
- Uses short SQLite WAL reads only (`state.db` and `kg.db` handles are dropped strictly before writing frames or sleeping).
- Checks session validity before every emitted frame (including `evolve_update`) so logout immediately closes active cookie SSE streams.
- Performs non-blocking disconnect detection so closed tabs promptly release their `MAX_SSE_CONNS` slot.

## Dedicated Self-Evolving & JEV Views (EN/KO, Dark/Light)

Each control-plane surface owns a dedicated full-width view in the left sidebar (`5`–`8`), built with `textContent`-only bilingual DOM updates, native `<progress>` meters, and clickable truncated SHA-256 / receipt hash pills:
1. **Skills HITL (`6`)**: `NeedsConfirm` promotion/retirement cards with explicit `owner_confirmed` checkbox (keyed by `decision:<bot>:<skill>:<content_sha256>` / `restore:<bot>:<batch>:<content_sha256>` so hash changes reset confirmation), `content_sha256` & on-disk hash mismatch warning, lint findings, visual eval progress bars (`d3_stage2_preserved_bps`, `rubric_score_bps`, `comparative_delta_bps`, `passed`, `jev_receipt_sha256`), quarantine grace days, `can_approve_promote`/`can_approve_retire` gating, Approve/Reject/Defer buttons, `.quarantine/` Restore cards, and registered skills inventory table.
2. **Knowledge & Ontology (`7`)**: `drift_halted` alert banner, KPI stat cards (types, predicates, entities, edges, drift score), `kg.db` capacity `<progress>` bar vs `256 MiB` (`max_page_count = 65536`), invariant violations, and Ring-16 snapshots with **inline two-step Rollback confirmation** before firing CSRF POST rollback.
3. **Providers & JEV (`5`)**: starts with **Connect an AI**, which combines **OAuth CLI Providers** (`[OAuth]` badges, managed account switcher [`applies_to_direct_cli: true`], separate masked Orca host selector [`applies_to_direct_cli: false`], `Refresh Providers` / `Sync to Router`) and **API & Local Providers** (`openai`, `anthropic`, `gemini`, `openrouter`, `ollama`, `llama-cpp`, `vllm` glass cards with curated+custom model ID input, 3-option auth selector `Local (keyless)` / `Stored API Key` / `Env Var` for `llama-cpp` and `vllm`, Stored API Key `0600` password field OR env-var name, SSRF-validated base URL, `Save` / `Test Saved` / `Use for the selected bot` / `Set Primary` / `Remove`; raw API keys are never echoed or stored in browser storage), plus runtime mode hero, RTK compression savings hero, bulkhead & idle-only P2 eval cards, per-backend circuit-breaker pills, Recent Routing Decisions table, and `Receipt v2` audit entries.
4. **Browser & CUA Gate (`8`)**: disabled-by-default opt-in safety hero for live-wired policy/gate evaluation (`jbs evolve cua-eval` & `/rpc` `cua.evaluate`; no external OS GUI driver is shipped), honest `Receipt v2` coverage (`0/0` when unevaluated), allowed/denied/`needs_confirm` KPI cards, guardrails summary, and recent denial log.

### Dynamic OAuth & API Model Picker & Coding Agent Composer

- **Mode / Model Picker**: dynamically populated from `GET /api/ui/providers` alongside router profiles (`router:*`), grouping logged-in CLI models as **`OAuth Models [OAuth]`** (`agent:<kind>/<model>`) and configured API/local provider models (default + custom + curated) as **`API & Local Models [API/Local]`** (`pinned:<provider>/<model>`), plus configured routes and `Custom pinned…`. Signed-out agents remain visibly locked and are excluded from live selection. `opencode` is **Coding-role only** (`supports_chat: false`) because it exposes no verified read-only/no-shell chat flag.
- **Chat ↔ Coding Agent Role Switch**: toggle the composer between **Chat** (`POST /api/ui/tasks`) and **Coding Agent** (`POST /api/ui/code`) with a workspace path input and `Dry-run` toggle. Dry-run renders the planned command preview and `Receipt v2` hash inline; write-capable runs surface a `NeedsConfirm` `[1]`/`[2]`/`[3]` HITL confirmation card (naming the exact `agent`, `model`, and redacted workspace) over SSE.
- **CLI Prompt Transport (stdin vs argv)**: `claude`, `codex`, `pi`, and `jeo chat` pass prompts via **stdin**; adapters whose installed CLIs do not support stdin in headless mode pass prompts in **argv** (`agy` via `-p=<prompt>`, `jeo launch`, `gemini -p`, `opencode run -- <prompt>`), so avoid placing raw secrets in prompts passed to argv-based CLIs (visible in local `ps`).

## Live Sync with `jbs tui` & `state.db` v11

`jbs ui` and `jbs tui` share SQLite WAL `state.db` at `SCHEMA_VERSION = 11` (sessions, tasks, team runs and paired devices; isolated from `kg.db` v1) for live cross-surface visibility and execution:

- **Dry-run isolation (`only_dry_run`)**: a `--dry-run` executor claims only tasks persisted with `--dry-run`, leaving live queued tasks untouched in `queued`.
- **Atomic claim + lease**: task claims and leases are acquired atomically inside SQLite `BEGIN IMMEDIATE` transactions.
- **Orderly stop & periodic stale-task recovery**: on macOS and Linux, `Ctrl+C` or `SIGTERM` makes `jbs ui` stop taking new requests, wait up to 10 seconds for open ones and up to 10 seconds for its running tasks, and then cancel what is left. Work owned by another executor is not touched. A second `Ctrl+C` exits at once, and so does any stop on Windows. Tasks left `running` by a sudden exit are cleaned up by the periodic dead-PID / expired-lease check of the next running `TaskExecutor`.
- **Bidirectional TUI sync**: a running `jbs tui` polls `latest_task_event_id` (~500 ms) via short SQLite WAL reads and refreshes tasks plus the `NeedsConfirm` inbox when the watermark advances, so tasks and confirmation requests created in the Web UI appear automatically without manual `/tasks` refresh.
- Note: per-bot router profile overrides selected in the UI and `/new` `reset_after_task_id` display watermarks are process-local UI state (not persisted in `state.db`).

> Note: Task state/queue bounds mirrored with `rattle/crates/task_fsm` are verified via static parity checks and Rust tests; `rattleCompilerExecuted: false` on macOS `arm64`.
