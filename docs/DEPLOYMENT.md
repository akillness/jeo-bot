# JeoBts (`jeo-bot`) Single-Node Deployment Guide (Option B)

This guide covers deploying a hardened, single-tenant `jeo-bot` node on a Linux VPS (or local macOS host) with split-privilege UDS isolation, TLS termination, at-rest encryption, continuous WAL replication, signed self-updates, and backups.

> **Consumer OAuth CLI Policy Warning**: Do **not** collect, share, pool, or proxy personal consumer CLI subscriptions (`claude`, `agy`, `codex`) across teams or multi-tenant deployments. For headless unattended servers, use explicit API keys/BYOK or enterprise cloud providers (Bedrock, Vertex, Azure).

## 1. Architecture Overview (Wave 5A)

- **`jeo-host`** (`jeo-bot host serve`): Trusted host authority listening on `$JEO_BOT_HOME/run/jeo-host.sock` (`0600` in `0700` dir, symlink-refusing) with kernel peer credential verification (`SO_PEERCRED` on Linux / `LOCAL_PEERCRED`+`LOCAL_PEERPID` on macOS) and the 10th Rattle-mirrored FSM (`peer_acl_fsm`).
- **`jeo-cell`** (`jeo-bot cell run`): Untrusted runtime child executed under `SandboxDriver` with scrubbed environment containing only `JEO_HOST_UDS`, ephemeral `JEO_CELL_TOKEN`, and `JEO_CELL_ROLE` — zero host secrets.
- **Reverse-Proxy Separation**: Web UI/API routes can optionally trust loopback proxy headers (`--trust-proxy-loopback` for Caddy OIDC/Passkey `X-Forwarded-User` or Tailscale Serve `Tailscale-User-Login`). This flag is **strictly disabled by default**, rejected on non-loopback binds, and webhook/channel ingress routes (`/v1/webhooks/*`, `/v1/channels/*`) always strip proxy identity headers and require HMAC/Ed25519 signatures.

## 2. Tailscale-First (Zero Public Ports)

```sh
# Start jeo-bot strictly on loopback with explicit public origin and Tailscale identity trust
jeo-bot serve --ui --host 127.0.0.1 --port 4789 --trust-proxy-loopback \
  --public-origin "https://your-node.tailnet.ts.net"

# Expose privately to your tailnet via Tailscale Serve
tailscale serve https / http://127.0.0.1:4789

# Liveness probe (exits 0 only when HTTP 200 {"status":"ok"})
jeo-bot healthcheck --url http://127.0.0.1:4789/healthz
```

## 3. Docker Compose + Caddy Auto-TLS + Litestream

```sh
export JEO_DOMAIN="bot.example.com"
export JEO_BOT_UI_TOKEN="$(openssl rand -hex 32)"
export LITESTREAM_S3_BUCKET="my-jeobot-backups"
export LITESTREAM_S3_ENDPOINT="https://<account>.r2.cloudflarestorage.com"
export LITESTREAM_ACCESS_KEY_ID="..."
export LITESTREAM_SECRET_ACCESS_KEY="..."

docker compose -f deploy/docker-compose.yml up -d --build
```

`deploy/docker-compose.yml` publishes `80:80` and `443:443` on `caddy` while keeping `jeo-bot` strictly loopback-bound (`127.0.0.1:4789`) inside the shared network namespace. `JEO_BOT_UI_TOKEN` (`>= 16` chars loopback, `>= 32` non-loopback) and `--public-origin` / `JEO_BOT_PUBLIC_ORIGIN` are honored directly.

## 4. At-Rest Encryption Options

1. **Encrypted Backups (default build, zero extra deps)**:
   Generate and store the backup passphrase in a `0600` file (or secret manager) first so the passphrase is never lost or printed on command lines:
   ```sh
   umask 077
   openssl rand -base64 24 > ~/.jeo-bot-backup.pass
   chmod 0600 ~/.jeo-bot-backup.pass

   JEO_BKP_PASS="$(cat ~/.jeo-bot-backup.pass)" jeo-bot backup create --out backup.jeobkp.enc --encrypt --passphrase-env JEO_BKP_PASS
   JEO_BKP_PASS="$(cat ~/.jeo-bot-backup.pass)" jeo-bot backup verify backup.jeobkp.enc --passphrase-env JEO_BKP_PASS
   ```
   **Excluded files** (not placed inside backups): `credentials.json`, `accounts.json`, `vault.enc`, `vault.key`, `vault.salt`, `router.json`, `daemon.token`, and `webhook-secrets.json`.
   - **Plaintext (`JEOBKP01`)** backups additionally omit `activity.key` and `activity-head.json` (reported in `excluded_files` and `notes`).
   - **Encrypted (`JEOBKPE1`)** backups **include** `activity.key` and `activity-head.json` so restored encrypted homes pass `jeo-bot activity verify-chain` immediately.
2. **Feature-Gated SQLCipher (`--features sqlcipher`)**:
   ```sh
   cargo build --release --locked --bin jeo-bot --features sqlcipher
   jeo-bot db status --json
   JEO_DB_PASS="$(cat ~/.jeo-bot-db.pass)" jeo-bot db encrypt --passphrase-env JEO_DB_PASS --out /var/lib/jeo-bot/state.enc.db
   # Run live commands against an encrypted state.db by supplying JEO_BOT_DB_KEY (64-hex or passphrase):
   JEO_BOT_DB_KEY="$(cat ~/.jeo-bot-db.pass)" jeo-bot db verify --json
   ```
   > **Scope note**: `JEO_BOT_DB_KEY` encrypts **`state.db` only**; **`kg.db` remains plaintext SQLite** (`kg_db_encrypted: false` in `jeo-bot db status --json`). Use full-volume encryption (Linux LUKS2 / macOS FileVault) or encrypted backups (`jeo-bot backup create --encrypt`) to protect `kg.db` at rest.
3. **Linux LUKS2 Full-Volume Encryption**:
   ```sh
   # Dry-run plan first (destructive once --apply --i-understand-data-loss are passed!):
   ./deploy/luks-setup.sh --device /dev/sdb --mount /var/lib/jeo-bot
   ```

## 5. Systemd / Launchd Service Units

- Linux: `deploy/systemd/jeo-host.service` and `deploy/systemd/jeo-cell@.service` (aligned `jeobot` user/group by default; for cross-UID separation, pass `--allow-peer-uid <uid>` or `JEO_HOST_ALLOW_PEER_UIDS=<uid>` to `jeo-host` with a `0750` group-owned socket dir and `0660` socket mode).
  - For each cell instance `%i`, create `/run/jeo-bot/cell-%i.env` (mode `0600`) containing `JEO_CELL_TOKEN=<token>` issued by `jeo-bot host acl issue`; `StateDirectory=jeo-bot/workspaces/%i` creates `/var/lib/jeo-bot/workspaces/%i` (`0700`) automatically (or pre-create it manually owned by `jeobot:jeobot`).
  - Pending cell credential-capture requests can be cleared with `jeo-bot host capture-resolve <id> [--dismiss]` (or from Governance -> Security in the Web UI). Revoking a token with `jeo-bot host acl revoke --id <peer_id>` immediately expires that token's pending capture requests and pending Sentinel approvals.
  - **Descendant termination guarantee (Linux vs. macOS)**: On Linux, `bubblewrap` enforces `--unshare-pid --die-with-parent` so detached or reparented children are terminated atomically at the kernel PID-namespace level. On macOS (where Seatbelt has no unprivileged PID namespace), a child process that calls `setsid()`, clears `JEO_CELL_RUN_ID` from its environment, and whose parent exits between polls (up to ~1 s after adaptive backoff) can escape the user-space process-tree and run-ID sweep; such a residual process remains confined by Seatbelt (`--sandbox enforce`) and its ephemeral `JEO_CELL_TOKEN` is revoked immediately when the cell exits or times out.
- macOS: `deploy/launchd/com.jeobot.host.plist` (replace `REPLACE_WITH_USER`; logs go to `~/Library/Logs/jeo-bot/`).

## 6. Telemetry & Signed Self-Updates

- Export redacted OTel JSONL logs:
  ```sh
  jeo-bot telemetry status --json
  jeo-bot telemetry export --format otel-json --out /tmp/otel.json
  ```
- Verify & apply signed updates (Ed25519 + SHA-256 + atomic `.prev` rollback):
  ```sh
  jeo-bot self-update --check --manifest-url https://releases.example.com/manifest.json --pubkey-hex <64-hex>
  jeo-bot self-update --apply --manifest-url https://releases.example.com/manifest.json --pubkey-hex <64-hex>
  jeo-bot self-update --rollback --target-bin /usr/local/bin/jeo-bot
  ```
