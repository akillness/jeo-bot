---
description: JeoBts per-prompt Jev + subagent, work-brench/main branch, and backup/<version> push workflow rules
alwaysApply: true
---

# JeoBts Branch, Jev & Subagent Workflow (`jeo-branch-workflow`)

이 규칙은 `JeoBts` 저장소에서 모든 AI 에이전트와 작업자가 **매 프롬프트 Jev + subagent**, **`work-brench`/`main` 브랜치 운영**, **`backup/<버전명>` 푸시 백업**을 일관되게 지키도록 강제한다.

## 1. Per-Prompt Jev + Subagent (`매 프롬프트 jev + subagent 이용`)

- **Jev on every prompt**:
  - Run `node ~/.agents/jev/jev-harness.mjs --profile "${JEV_PROFILE:-agy}"` (with configured `local -> api` fallback).
  - Follow the PreInvocation hook's `route-skills` output, or invoke `route-skills --top-k 2` when routing skills manually.
  - Run `review` before risky, structural, merge, or push actions, and record the Receipt v2 SHA-256 honestly (including which path/model actually ran: local daemon vs. `api` fallback).
  - Never claim local Qev/Jev execution succeeded when an `api` fallback ran or a check was skipped.
- **Subagents (`invoke_subagent`)**:
  - Delegate scoped research, parallel implementation with disjoint file ownership, or independent verification to subagents on every prompt where appropriate.
  - Keep edits minimal and verify subagent outputs before integrating.

## 2. Branch Policy (`main` & `work-brench`)

- **`main`**:
  - Always maintain `main` as the **most up-to-date verified integrated branch**, synced with `origin/main`.
  - **NEVER** edit files directly on `main`.
  - **NEVER** force-push `main`, rewrite history, or bypass hooks.
- **`work-brench`**:
  - Exact branch name: **`work-brench`** (do not rename or substitute).
  - All active development, features, bug fixes, rules, docs, and `app/` work MUST happen on `work-brench`.

## 3. Push / Merge / Backup Policy (`backup/<버전명>`)

When shipping changes from `work-brench` to `origin`:

1. **Mandatory verification gates on `work-brench`** (plus Jev pre-merge `review`):
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - `cargo build --release --bin jbs`
   - `node scripts/check-version.mjs`
   - `node scripts/check-rattle-parity.mjs`
   - `node scripts/check-package.mjs`
   - `npm test`
   - `cd app && flutter analyze && flutter test` (whenever `app/` changes)
2. **Sync `main` with `origin/main`** via fast-forward only (`git fetch origin main && git checkout main && git merge --ff-only origin/main`). Never force-push `main` and never skip verification hooks.
3. **Merge verified `work-brench` into `main`**.
4. **Create a versioned backup branch `backup/<버전명>`** from the merged `main` commit (e.g., `backup/v0.0.6`, matching `package.json` / `Cargo.toml` version).
   - If `backup/<버전명>` already exists locally or on `origin`, use **`backup/<버전명>-<suffix>`** instead.
   - **NEVER** overwrite, force-push, or force-delete existing `backup/*` branches.
5. **Push `main` and `backup/<버전명>` to `origin`**:
   - `git push origin main backup/<버전명>`
6. **Return to `work-brench` and fast-forward sync it to `main`**:
   - `git checkout work-brench && git merge --ff-only main`

### Helper Script

Use `.agents/scripts/push-with-backup.sh` to execute steps 2–6 safely:

```bash
.agents/scripts/push-with-backup.sh [--version <버전명>] [--dry-run]
```

- Run with `--dry-run` first to inspect the exact command plan without mutating git state.
- Pass `--version <버전명>-<suffix>` if the default `v<package.json version>` backup branch already exists.

## 4. Recorded Jev Review Receipt

- Receipt v2 SHA-256: `2930c5afce284ac46cf2801f01efb26f9b1c081cc65162d983051de6bb6bada5`
- Backend / Model (honest report): `api` fallback (`jev-1.14.0`) — local `qev` daemon was unavailable.
- Verdict: `proposal_only`
