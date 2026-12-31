# `JeoBts` Terminal TUI & ThinkingLevel Guide

`jbs` (and `jbs tui`) launches a full `ratatui` + `crossterm` terminal UI when attached to an interactive TTY, with automatic plain REPL fallback when non-TTY or when `--plain` / `--no-tui` is passed.

![JeoBts inside the terminal: Jeo gets a request for a birthday plan and answers, then the list of tasks opens](./assets/tui-workflow.gif)

## Layout (6 Views)

`jbs tui` has six views (`Alt+1..6`, `F1..F6`, or `/view <1..6|chat|activity|skills|memory|accounts|screen>`) with the same data and mostly the same names as the web page. `/lang en|ko` switches the language at once; some short notices and the help of the slash commands stay in English.

| View | Where it is on the web page |
|---|---|
| Chat | The conversation |
| Activity | **Activity** |
| Skills | **Settings**, then **Skills** |
| Memory | **Settings**, then **Memory** |
| AI accounts | **Settings**, then **AI accounts** and **JEV** |
| Screen control | **Settings**, then **Screen control** |

Two things have other names here. The modes of JEV are called Shadow, Advisory and Enforce; on the web page they are **Watch**, **Assist** and **Strict**. The answers to a question are longer, for example "Proceed as requested" for **Go ahead**, but their numbers are the same.

The team, Slack and Discord channels, groups and your phone are set up on the web page or with `jbs team`, `jbs channel`, `jbs room` and `jbs mobile`.

- **Top status header & 6-view tab strip**: active `@bot` (`[dry-run]` / `[code]`), mode, `think:<level>`, live task counters, and the tab bar (`[1] Chat  [2] Activity  [3] Skills  [4] Memory  [5] AI accounts  [6] Screen control`). The counters are in words (`Working`, `Waits for you`, `Done`, `Failed`). Where a window has no room for them, the size of the memory goes first, then `Failed`, and then letters stand for the words: `R:`, `C:` and `D:`.
- **View 1: Chat & Coding Agent (`대화`)**: dual-pane sidebar with the tasks + correlated answer/confirmation pane with scrubbed workspace (`redact_workspace_display`), a confirmation card with numbered answers, and non-clobbering UTF-8/CJK input bar. A task that changes files has three answers (go ahead, only read, cancel); any other task has two (go ahead, cancel). The message that you have just sent is selected, so its answer appears here. A card that starts to wait comes up by itself too, unless you have chosen an older task, are writing or have another card or a picker open. The notice line then names the keys that open it.
- **View 2: Activity (`활동`)**: filter bar (`f` cycles `All | Waits for you | Working | Done`), task list, detail inspector, and `x` cancel. The keys `1` to `3` give the answer with that number at once, and `Up`/`Down` choose the task. The view opens at the newest task, unless you have chosen another one there since your last message.
- **View 3: Skills (`스킬`)**: the skills that wait for you (name, `Test passed` or `Test failed`, the score, and a warning if the file on the disk is a different one) and the skills that are set aside, with `[a]` approve, `[d]` reject, and `[u]` restore (all enforced by server `skill_lifecycle_fsm` / SHA-256 gates).
- **View 4: Memory (`기억`)**: how much is in the memory, drift and its limit, problems, the saved states `v1..vN`, and the way back to one of them in **two steps** (`r` asks, `y` says yes, `n`/`Esc` says no).
- **View 5: AI accounts (`AI 계정`)**: all 7 CLI agents tagged `[OAuth]` with their state (`Connected`, `Sign-in needed`, `Not installed`), masked active managed account, number of models, inline managed-account switcher (`Left`/`Right` or `h`/`l`, then `Enter`), `[r]` refresh, `[s]` sync router, PLUS all 7 API/local providers tagged `[API]` / `[Local]` (`openai`, `anthropic`, `gemini`, `openrouter`, `ollama`, `llama-cpp`, `vllm` with `auth_source`, their state (`Connected`, `Does not answer yet`, `Needs a key`, `Not set up`), default/custom model), `/login` menu, `[c]`/`[e]` (or `[l]` on API rows) provider config modal, `[t]` live connectivity test, and below them the mode and the last answers of JEV, what RTK has saved, and the last receipts.
- **View 6: Screen control (`화면 조작`)**: whether it is on, the limits, how many requests were allowed, refused or asked you first, how many have a receipt, and the last entries.
- **Privacy parity**: every rendered task result, error, workspace, account label, and audit row passes through ANSI/BiDi stripping, secret redaction, email masking (`a***@example.test`), and host-path scrubbing (`~/...` / `.../<basename>`).

## Keybindings

| Key | Action |
|---|---|
| `Ctrl+M` | Open/close Model & Profile picker popup (`router:<profile>` vs `pinned:<provider>/<model>`). On legacy non-kitty terminals where `Ctrl+M` maps to Enter, use `/model`. |
| `Ctrl+T` | Open/close `ThinkingLevel` picker popup (`auto`, `off`, `low`, `medium`, `high`, `max`). |
| `Tab` / `Shift+Tab` | Autocomplete `/` slash commands, or cycle focus (`Input -> Sidebar -> Main`). |
| `Alt+1..6` / `F1..F6` | Switch directly between the 6 views (`Chat`, `Activity`, `Skills`, `Memory`, `AI accounts`, `Screen control`). |
| `Ctrl+B` | Cycle through the bots that are not paused. |
| `Alt+7..9` | Jump to the 7th to 9th task in the sidebar. |
| `Up` / `Down` | Move task selection (`Sidebar`), confirmation choice (`NeedsConfirm` in `Main` of view 1 or empty `Input`), or scroll answer body (`Main` of view 1). |
| `PageUp` / `PageDown` | Views 1 and 2: scroll the main pane, also while you write (`Main`, `Input`). If a long confirmation is open, its text scrolls and the answers stay in view. |
| `Enter` | Submit prompt/slash command (`Input`), select picker item, or confirm exact selected `NeedsConfirm` task (`Main` of view 1 or empty `Input`). |
| `1` to `3` | View 2: give the answer with that number (`Main`). |
| `x` | Cancel selected non-terminal task (`Sidebar`, or `Main` of view 2). |
| `Esc` | Close active popup, or return focus to `Input`. |
| `Ctrl+C` | Quit cleanly (RAII terminal guard + panic hook always restore raw mode and cursor). |

## Slash Commands

`/login [provider]`, `/api [provider]`, `/logout <agent|provider>`, `/provider [list|refresh|config <p>|set <p> ...|unset <p>|test <p>|select <p> [m]]`, `/model`, `/mode`, `/view <1..6|chat|activity|skills|memory|accounts|screen>`, `/lang <en|ko>`, `/workspace <dir>`, `/dry-run [on|off]`, `/account [list|select <agent> <acct>]`, `/skill <approve|reject|restore> <name>`, `/ontology <rollback <ver>|confirm|cancel>`, `/sync`, `/cua`, `/agents [refresh]`, `/role [chat|coding]`, `/code <prompt>`, `/thinking`, `/profile`, `/tasks`, `/status`, `/confirm <id> <n>`, `/cancel <id>`, `/team [approve|cancel|<part> done|retry|stop]`, `/followup <id> <prompt>`, `/new`, `/bot [slug]`, `/help`, `/quit`.

- `/mode` is an alias of `/model`, and the `Ctrl+M` picker dynamically includes logged-in OAuth models (`agent:<kind>/<model>` tagged `[OAuth]`) AND configured API/local provider models (`pinned:<provider>/<model>` tagged `[API]`/`[Local]`, including custom model IDs) alongside `router:<profile>`.
- `/login [provider]` opens the unified `LoginMenu` modal (or targets a specific OAuth CLI agent or API/local provider; `gemini` configures the Gemini API provider while `gemini-cli` runs CLI OAuth). `/api [provider]` opens the `ProviderConfig` modal directly with masked `*` API key input, `Ctrl+S` save, auth-mode toggle (`local`/`stored_key`/`env_var` for `llama-cpp` and `vllm`), base URL, and live test; secret flags on slash lines are rejected. `/logout <agent|provider>` logs out an OAuth agent or removes a stored API/local provider entry.
- `/provider [list|refresh|config <p>|set <p> ...|unset <p>|test <p>|select <p> [m]]` opens View 5, refreshes both OAuth and API/local status, opens the config modal, probes connectivity, removes credentials, or switches to any ready OAuth/API/local provider + model without leaving the terminal (also works in plain REPL; `/model <provider>` accepts a single provider token).
- `/agents [refresh]` displays installed/logged-in CLI agents and available model counts, syncing the model picker in place; `/role [chat|coding]` toggles plain prompt submission between chat and workspace-scoped coding runs, and `/code <prompt>` submits a coding-agent task directly (with 1-based HITL confirmation).
- `/confirm <id> <n>` uses **1-based** numbering matching the confirmation card options and is executed atomically under SQLite `BEGIN IMMEDIATE` so wrong-task or duplicate approvals are rejected.

## Working with the Team

When [the bot team](./TEAM.md) is on, a normal message to the host bot can start a team run. Messages with a fixed model, account, agent or workspace, and `/followup`, stay with the host bot.

**In the terminal UI**

- The notice line says "The team works on it", with the number of the run. The parts appear as tasks in the sidebar.
- A part that changes files waits for you like any other task. The notice line names the command, for example `/confirm 7 <n>`, and the card of the task lists the answers. A later notice may take its place, but the counter in the header (`Waits for you` or `C:`) stays until you have answered.
- At the end the notice says `The team is done: #<task> has the answer`. The answer comes up by itself unless you are busy with something else; choose that task to read it then. In every task the answer comes first and the prompt follows. `PageUp` and `PageDown` scroll the text, also while you write.
- `/team` shows every open run in the main pane: what waits for you, what to type and the parts. If no bot can take a part that changes files, it also says why. This includes runs that you started on the web page or with `jbs team run`. Scroll with `PageUp` and `PageDown`, and choose another task to leave it.
- `/team approve` starts a plan, `/team <part> done|retry|stop` answers a question about a part, and `/team cancel` stops the run. If several runs are open, put the run first: `/team <run> cancel`.

**In the plain chat** (`jbs --plain` or `jbs chat`)

| Command | Action |
|---|---|
| `/team` | Shows the open team run again and follows it |
| `/team approve` | Starts a plan that waits for you |
| `/team <part> done\|retry\|stop` | Answers a question about a part |
| `/team cancel` | Stops the run |
| `/confirm <id> <n>` | Confirms a part that changes files |

If several runs of the chat are open, `/team` lists them. Put the number of the run or its id first to choose one: `/team 2` shows run 2, and `/team 2 approve` starts its plan. The questions that the chat prints already contain the whole command.

The answer is printed when the run is done. If you close the chat earlier, the run stays open and goes on when JeoBts runs again. A message that starts with `@<bot>` goes straight to that bot, without the team.

## `ThinkingLevel` (3-Tier Precedence & Provider Mapping)

Precedence (highest to lowest):

1. **Session / request override**: `--thinking <level>`, `/thinking <level>`, or `Ctrl+T` (`session`).
2. **Per-bot default**: `bot.json` `thinking` (also accepts `thinking_level` alias) via `create`/`edit --thinking <level>` (`bot`). Pass `--thinking ""` on `edit` to clear.
3. **Global default**: `router.json` `default_thinking` via `jbs setup` or `jbs router init --thinking <level>` (`global`, defaults to `auto`).

| Provider | Mapping |
|---|---|
| `claude-cli` | `low`/`medium`/`high`/`max` → `--effort <level>` (if `--effort` is rejected by CLI, retries without it and reports effective `auto` with `thinking_note`); `off` omits `--effort` and reports effective `auto` with `thinking_note` (`claude-cli` cannot disable thinking); `auto` omits `--effort`. |
| `anthropic` | `auto` omits both `thinking` and `output_config`; `off` omits `thinking` and reports effective `off` on models that do not think by default, or effective `auto` with `thinking_note` on think-by-default models (Opus 5+, Sonnet 5+, Haiku 5.5+, Fable 5+); explicit `low`/`medium`/`high`/`max` sends adaptive thinking (`thinking: { type: "adaptive" }` + `output_config: { effort }`) on current Claude models (4.6+, Opus 4.7+, Sonnet 5+, etc.), reserving legacy `budget_tokens` (`1024`/`4096`/`10240`/`24576`, `< max_tokens`) only for explicitly older Claude 3.7 / 4.0–4.5 models. |
| `openai` | Reasoning models (`o1`, `o3`, `o4`, `gpt-5` excl. `gpt-5-chat`, `codex-*`): `reasoning_effort` (`max` clamped → `high` with note), uses `max_completion_tokens`, omits `temperature`; `off` omits `reasoning_effort` and reports effective `auto` with note. Standard models omit `reasoning_effort` and report effective `off` with note when `low..max` is requested. |
| `gemini` | `generationConfig.thinkingConfig.thinkingBudget` (`off=0`, `low=1024`, `medium=4096`, `high=8192`, `max=24576`, skips `thought: true` parts). |
| `ollama` | Calls `/v1/chat/completions`, which does not support Ollama's native `/api/chat` `think` toggle; `think` is omitted and effective `auto` is reported (with `thinking_note` when non-`auto` is requested). |
| `llama-cpp` / `vllm` | Calls `/v1/chat/completions` with optional `Authorization: Bearer` header and `reasoning_content`/`reasoning` fallback when `content` is empty; uses server/model default thinking and reports effective `auto` (with `thinking_note` when non-`auto` is requested). |
| `router` (`auto`) | Keeps `anthropic` routes on `auto` (no forced `thinking` payload on current models); non-Anthropic routes map `cheap`/`fast` → `low`; `balanced` → `medium`; `coding`/`reasoning` → `high`. |

## Headless Parity & Plain Fallback

> **Queue execution model**: Headless `jbs tasks submit` enqueues tasks into SQLite v11 (`tasks` / `task_events`; `kg.db` v1 is stored separately) without executing them in the submit process. Queued tasks are claimed and executed when `jbs` / `jbs tui` (or another process running `TaskExecutor`) is active. A `--dry-run` TUI/executor claims only queued tasks persisted with `--dry-run`, leaving live queued tasks untouched in `queued`. Passing `--bot <name>` requires an existing bot (unknown slugs fail cleanly without starting an executor). Persisted `--dry-run` flags and options remain enforced even when picked up by a live executor.

```bash
jbs --plain
jbs tui --no-tui --bot secretary
jbs tasks list [--bot <slug>] [--state <state>] [--json]
jbs tasks submit <bot> <prompt...> [--thinking <level>] [--followup <id>] [--require-confirm] [--dry-run] [--json]
jbs tasks show <id> [--events-limit <n>] [--json]
jbs tasks confirm <id> <choice_1_based> [--json]
jbs tasks cancel <id> [--reason <text>] [--json]
```

Task states and bounds (`MAX_CONCURRENT_TASKS = 4`, `MAX_TASK_QUEUE_DEPTH = 64`, `MAX_TASK_TITLE_CHARS = 120`, `MAX_CONFIRM_OPTIONS = 6`) are mirrored in `rattle/crates/task_fsm` and persisted in SQLite v11 (`tasks` and `task_events` tables, secret-redacted, shared live via SSE with `jbs ui`).
