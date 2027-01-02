# Orca Parity Matrix

This document tracks read-only feature parity between **JeoBts** (`jbs`) and **Orca** surfaces across the web UI, API endpoints, and Orca bridge layer.

> All newly added workspace/file/diff/PR/Orca inspector endpoints are **read-only**. Mutating operations are intentionally excluded by policy.

## 1. Seven-Area Parity Matrix

| # | Area | JeoBts Status | Read-Only API Surface | Web UI (`955-workspace.js`) | Notes |
| --- | --- | --- | --- | --- | --- |
| 1 | **Bots** | Existing + integrated | `GET /api/ui/bots`, `GET /api/ui/bots/:slug` | Existing bot list & `botedit` page | Bot selector supplies the `bot` query parameter for workspace inspection. |
| 2 | **Workspace / Worktree** | Added (read-only) | `GET /api/ui/workspace/info?bot=<slug>` | Tab: **Workspace & Worktrees** | Shows root path, repository, branch, HEAD, dirty state, and worktree list. |
| 3 | **File Viewer** | Added (read-only) | `GET /api/ui/files/tree?bot=<slug>&path=<rel>`, `GET /api/ui/files/read?bot=<slug>&path=<rel>` | Tab: **Files** | Safe directory browsing and read-only text preview; binary and truncated files handled gracefully. |
| 4 | **Browser Viewer** | Read-only surface only | `GET /api/ui/orca/surfaces` (read-only discovery) | Tab: **Orca** | Reports available Orca surfaces; script execution and cookie access are blocked. |
| 5 | **Diff** | Added (read-only) | `GET /api/ui/workspace/diff?bot=<slug>&staged=0\|1` | Tab: **Diff** | Toggles between unstaged (`staged=0`) and staged (`staged=1`) diffs with changed file summary. |
| 6 | **PR** | Added (read-only) | `GET /api/ui/workspace/pr?bot=<slug>` | Tab: **PR** | Displays PR number, title, state, base/head branches, checks, and safe `http(s)` link. |
| 7 | **Agent Sessions** | Existing + Orca surface status | Existing `/api/ui/sessions*`, `GET /api/ui/orca/surfaces` | Existing sessions view + Tab: **Orca** | Shows bridge availability and enforces read-only surface policy. |

## 2. Read-Only API Endpoints & Orca Bridge Methods

| Endpoint | Method | Query Params | Purpose |
| --- | --- | --- | --- |
| `/api/ui/workspace/info` | `GET` | `bot` | Inspect bot workspace path, git repository metadata, and worktrees. |
| `/api/ui/files/tree` | `GET` | `bot`, `path` (optional) | List directory entries under the bot's workspace root. |
| `/api/ui/files/read` | `GET` | `bot`, `path` | Read a workspace file safely with binary/truncation metadata. |
| `/api/ui/workspace/diff` | `GET` | `bot`, `staged` (`0` or `1`) | Return changed files and unified diff patch. |
| `/api/ui/workspace/pr` | `GET` | `bot` | Inspect the pull request associated with the current branch. |
| `/api/ui/orca/surfaces` | `GET` | — | Enumerate Orca bridge surfaces and their read-only availability. |

### Orca Bridge Contract

The web UI consumes normalized JSON responses and handles:
- `available: false` (shows `reason`/`message` warning without breaking the page),
- empty results (localized empty-state message in `en` and `ko`),
- `401` responses (delegates to `showAuthOverlay`),
- non-2xx responses (localized error banner with retry action).

## 3. Explicit Security Exclusions

The following Orca capabilities are **explicitly excluded** and must remain disabled/blocked in the read-only bridge:

- **`browser eval` / `browser exec` / `browser cookie`**: Arbitrary JavaScript execution, remote browser command execution, and session/cookie extraction are prohibited.
- **`terminal send`**: Sending keystrokes or commands into active terminal sessions is prohibited.
- **`plugin test` / `plugin check` / `plugin install`**: Executing or installing plugins from the inspector UI is prohibited.

### UI Safety Guarantees

- `crates/jeo-bot-orch/assets/app/955-workspace.js` constructs all DOM nodes via `el()` / `textContent` / `clearNode()` and never uses `innerHTML` with untrusted content.
- External PR links are validated against `/^https?:\/\//i` and rendered with `rel="noopener noreferrer"`.
- The inspector panel is inert on page startup and only renders/fetches when `openWorkspacePanel()` or `renderWorkspacePanel()` is invoked.
