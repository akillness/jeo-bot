# AGENTS.md

Repository instructions for AI agents working on `jeo-bot`:

1. Keep `#![forbid(unsafe_code)]` enabled across all 12 crates under `crates/` (including `jeo-bot-jev`, `jeo-bot-kg`, and `jeo-bot-plugins`).
2. Keep Cargo dependencies lean (no `tokio`, `reqwest`, `hyper`/`axum`, or `clap`).
3. Maintain 1:1 constant and semantic parity between `rattle/crates/*` and `crates/jeo-bot-policy`. Run `node scripts/check-rattle-parity.mjs` after any policy edit.
4. Never claim Rattle proofs were machine-checked by `rattle`/`antt` unless the compiler was actually executed on x86-64 Linux (`rattleCompilerExecuted: false` on macOS `arm64`).
5. Never commit secrets, `target/`, `dist/`, SQLite `.db*` files, or `.env*` files.
6. Run before pushing:
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - `cargo build --release --bin jeo-bot`
   - `node scripts/check-rattle-parity.mjs`
   - `node scripts/check-package.mjs`
   - `node --test test/npm-cli.test.mjs`
7. Standing workflow, branch, verification & backup rules:
   - Use Jev on every prompt (`local -> api` fallback via `node ~/.agents/jev/jev-harness.mjs --profile "${JEV_PROFILE:-agy}"`), and use subagents when requested or appropriate.
   - Keep `main` as the primary branch, always updated with the latest verified integrated version by merging completed work branches.
   - Keep `work-bench` (typo alias: `work-brench`) as the working/staging integration branch.
   - Before updating `main`, ALWAYS run mandatory final verification on `work-bench` (all checks in rule 6 plus UI checks as applicable) and confirm 100% pass.
   - Manage versioned backup snapshots under `backup/<버전명>` (e.g., `backup/v0.0.4`, `backup/wave5b`) whenever updating `main` or cutting a milestone/version, and never force-delete backup branches.
   - For active locked worker dispatches (`NO merge/push`), finish and report that worker dispatch cleanly first, then integrate via `work-bench` final verification → `backup/<버전명>` → `main`.
