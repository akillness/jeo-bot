# `jeo-bot` Terminal TUI & ThinkingLevel Guide

`jeo-bot` (and `jeo-bot tui`) launches a full `ratatui` + `crossterm` terminal UI when attached to an interactive TTY, with automatic plain REPL fallback when non-TTY or when `--plain` / `--no-tui` is passed.

## Layout

- **Top status header**: active `@bot` (with `[dry-run]` when offline and `[code]` when `AgentRole::Coding` is active), execution mode (`router:<profile>`, `agent:<kind>/<model>`, or `pinned:<provider>/<model>`), `think:<level>` (plus provenance `session` / `bot` / `global` in the border), live task counters (`RUN · CONFIRM · DONE` on wide terminals; compact `R/C/D` and width-clamped mode on 80-column terminals), and memory/savings summary.
- **Left sidebar (`Tasks & Inbox`)**: scrollable `#id` task queue showing animated spinner (`RUN`), colored status pill (`QUEUE`, `RUN`, `CONFIRM`, `DONE`, `FAIL`, `CANC`), fallback badge (`↺<n>`), and truncated title.
- **Right main pane**: correlated answer card (`#id`, title, provider/model, effective `thinking_level`, `thinking_note`, latency, fallbacks), interactive numbered confirmation card for `NeedsConfirm` tasks, scrollable prompt/response body, and recent live stage/fallback event log.
- **Bottom input bar**: UTF-8 / CJK-safe non-clobbering input buffer (background task events never disturb in-progress typing) with dynamic `/` slash-command hints.

## Keybindings

| Key | Action |
|---|---|
| `Ctrl+M` | Open/close Model & Profile picker popup (`router:<profile>` vs `pinned:<provider>/<model>`). On legacy non-kitty terminals where `Ctrl+M` maps to Enter, use `/model`. |
| `Ctrl+T` | Open/close `ThinkingLevel` picker popup (`auto`, `off`, `low`, `medium`, `high`, `max`). |
| `Tab` / `Shift+Tab` | Autocomplete `/` slash commands, or cycle focus (`Input -> Sidebar -> Main`). |
| `Alt+1..9` | Jump directly to task #1..9 in the sidebar. |
| `Up` / `Down` | Move task selection (`Sidebar`), confirmation choice (`NeedsConfirm` in `Main` or empty `Input`), or scroll answer body (`Main`). |
| `Enter` | Submit prompt/slash command (`Input`), select picker item, or confirm exact selected `NeedsConfirm` task (`Main` or empty `Input`). |
| `x` | Cancel selected non-terminal task (`Sidebar`). |
| `Esc` | Close active popup, or return focus to `Input`. |
| `Ctrl+C` | Quit cleanly (RAII terminal guard + panic hook always restore raw mode and cursor). |

## Slash Commands

`/model`, `/mode`, `/agents [refresh]`, `/role [chat|coding]`, `/code <prompt>`, `/thinking`, `/profile`, `/tasks`, `/status`, `/confirm <id> <n>`, `/cancel <id>`, `/followup <id> <prompt>`, `/new`, `/bot [slug]`, `/help`, `/quit`.

- `/mode` is an alias of `/model`, and the `Ctrl+M` picker dynamically includes logged-in CLI agent models (`agent:<kind>/<model>` tagged `[discovered]` or `[catalog]`, excluding signed-out agents) alongside `router:<profile>` and direct API presets.
- `/agents [refresh]` displays installed/logged-in CLI agents and available model counts, syncing the model picker in place; `/role [chat|coding]` toggles plain prompt submission between chat and workspace-scoped coding runs, and `/code <prompt>` submits a coding-agent task directly (with 1-based HITL confirmation).
- `/confirm <id> <n>` uses **1-based** numbering matching the confirmation card options and is executed atomically under SQLite `BEGIN IMMEDIATE` so wrong-task or duplicate approvals are rejected.

## `ThinkingLevel` (3-Tier Precedence & Provider Mapping)

Precedence (highest to lowest):

1. **Session / request override**: `--thinking <level>`, `/thinking <level>`, or `Ctrl+T` (`session`).
2. **Per-bot default**: `bot.json` `thinking` (also accepts `thinking_level` alias) via `create`/`edit --thinking <level>` (`bot`). Pass `--thinking ""` on `edit` to clear.
3. **Global default**: `router.json` `default_thinking` via `jeo-bot setup` or `jeo-bot router init --thinking <level>` (`global`, defaults to `auto`).

| Provider | Mapping |
|---|---|
| `claude-cli` | `low`/`medium`/`high`/`max` → `--effort <level>` (if `--effort` is rejected by CLI, retries without it and reports effective `auto` with `thinking_note`); `off` omits `--effort` and reports effective `auto` with `thinking_note` (`claude-cli` cannot disable thinking); `auto` omits `--effort`. |
| `anthropic` | `auto` omits both `thinking` and `output_config`; `off` omits `thinking` and reports effective `off` on models that do not think by default, or effective `auto` with `thinking_note` on think-by-default models (Opus 5+, Sonnet 5+, Haiku 5.5+, Fable 5+); explicit `low`/`medium`/`high`/`max` sends adaptive thinking (`thinking: { type: "adaptive" }` + `output_config: { effort }`) on current Claude models (4.6+, Opus 4.7+, Sonnet 5+, etc.), reserving legacy `budget_tokens` (`1024`/`4096`/`10240`/`24576`, `< max_tokens`) only for explicitly older Claude 3.7 / 4.0–4.5 models. |
| `openai` | Reasoning models (`o1`, `o3`, `o4`, `gpt-5` excl. `gpt-5-chat`, `codex-*`): `reasoning_effort` (`max` clamped → `high` with note), uses `max_completion_tokens`, omits `temperature`; `off` omits `reasoning_effort` and reports effective `auto` with note. Standard models omit `reasoning_effort` and report effective `off` with note when `low..max` is requested. |
| `gemini` | `generationConfig.thinkingConfig.thinkingBudget` (`off=0`, `low=1024`, `medium=4096`, `high=8192`, `max=24576`, skips `thought: true` parts). |
| `ollama` | Calls `/v1/chat/completions`, which does not support Ollama's native `/api/chat` `think` toggle; `think` is omitted and effective `auto` is reported (with `thinking_note` when non-`auto` is requested). |
| `router` (`auto`) | Keeps `anthropic` routes on `auto` (no forced `thinking` payload on current models); non-Anthropic routes map `cheap`/`fast` → `low`; `balanced` → `medium`; `coding`/`reasoning` → `high`. |

## Headless Parity & Plain Fallback

> **Queue execution model**: Headless `jeo-bot tasks submit` enqueues tasks into SQLite v5 (`tasks` / `task_events`; `kg.db` v1 is stored separately) without executing them in the submit process. Queued tasks are claimed and executed when `jeo-bot` / `jeo-bot tui` (or another process running `TaskExecutor`) is active. A `--dry-run` TUI/executor claims only queued tasks persisted with `--dry-run`, leaving live queued tasks untouched in `queued`. Passing `--bot <name>` requires an existing bot (unknown slugs fail cleanly without starting an executor). Persisted `--dry-run` flags and options remain enforced even when picked up by a live executor.

```bash
jeo-bot --plain
jeo-bot tui --no-tui --bot secretary
jeo-bot tasks list [--bot <slug>] [--state <state>] [--json]
jeo-bot tasks submit <bot> <prompt...> [--thinking <level>] [--followup <id>] [--require-confirm] [--dry-run] [--json]
jeo-bot tasks show <id> [--events-limit <n>] [--json]
jeo-bot tasks confirm <id> <choice_1_based> [--json]
jeo-bot tasks cancel <id> [--reason <text>] [--json]
```

Task states and bounds (`MAX_CONCURRENT_TASKS = 4`, `MAX_TASK_QUEUE_DEPTH = 64`, `MAX_TASK_TITLE_CHARS = 120`, `MAX_CONFIRM_OPTIONS = 6`) are mirrored in `rattle/crates/task_fsm` and persisted in SQLite v5 (`tasks` and `task_events` tables, secret-redacted, shared live via SSE with `jeo-bot ui`).
