# AGENTS.md

Repository instructions for AI agents working on `JeoBts`:

1. Keep `#![forbid(unsafe_code)]` enabled across all 12 crates under `crates/` (including `jeo-bot-jev`, `jeo-bot-kg`, and `jeo-bot-plugins`).
2. Keep Cargo dependencies lean (no `tokio`, `reqwest`, `hyper`/`axum`, or `clap`).
3. Maintain 1:1 constant and semantic parity between `rattle/crates/*` and `crates/jeo-bot-policy`. Run `node scripts/check-rattle-parity.mjs` after any policy edit.
4. Never claim Rattle proofs were machine-checked by `rattle`/`antt` unless the compiler was actually executed on x86-64 Linux (`rattleCompilerExecuted: false` on macOS `arm64`).
5. Never commit secrets, `target/`, `dist/`, SQLite `.db*` files, or `.env*` files.
6. Keep `package.json` (`name: "jeobts"`) and `Cargo.toml` versions strictly in sync using monotonic `+0.0.1` patch increments (`npm run bump:patch` -> `0.0.1`, `0.0.2`, `0.0.3`, ...).
7. Run before pushing:
   - `cargo fmt --all -- --check`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo test --workspace`
   - `cargo build --release --bin jbs`
   - `node scripts/check-version.mjs`
   - `node scripts/check-rattle-parity.mjs`
   - `node scripts/check-package.mjs`
   - `npm test` (npm, Bun, Web UI, launcher and packaging tests)
8. The web page is one script and one style sheet, cut into parts in `crates/jeo-bot-orch/assets/app/` and `assets/css/`. A new part also needs its line in `crates/jeo-bot-orch/src/ui/page_files.rs`, in the order of the names. A new test file in `test/` runs only when it is named in `scripts.test` of `package.json` and in `.github/workflows/ci.yml` (write the name out; `*` does not work on Windows).
9. Follow `.agents/rules/jeo-branch-workflow.md`: use Jev + subagents on every prompt, keep all active work on branch `work-brench`, keep `main` as the latest verified integrated branch synced with `origin/main` (never edit directly on `main`), merge `work-brench` into `main` on push only after mandatory verification gates + Jev `review`, create and push a versioned `backup/<버전명>` branch (e.g., `backup/v0.0.6`, or `backup/<버전명>-<suffix>` if taken; never overwrite or force-delete `backup/*`), and fast-forward sync `work-brench` back to `main` (helper: `.agents/scripts/push-with-backup.sh [--version <버전명>] [--dry-run]`).
