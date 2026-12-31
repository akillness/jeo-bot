# AGENTS.md

Repository instructions for AI agents working on `JeoBts`:

1. Keep `#![forbid(unsafe_code)]` enabled across all 11 crates under `crates/` (including `jeo-bot-jev` and `jeo-bot-kg`).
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
