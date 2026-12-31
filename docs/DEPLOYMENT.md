# JeoBts (`jeo-bot`) Single-Node Deployment Guide (Option B)

This guide covers deploying a hardened, single-tenant `jeo-bot` node on a Linux VPS (or local macOS host) with split-privilege UDS isolation, TLS termination, at-rest encryption, continuous WAL replication, signed self-updates, and backups.

> **Consumer OAuth CLI Policy Warning**: Do **not** collect, share, pool, or proxy personal consumer CLI subscriptions (`claude`, `agy`, `codex`) across teams or multi-tenant deployments. For headless unattended servers, use explicit API keys/BYOK or enterprise cloud providers (Bedrock, Vertex, Azure).

## 1. Architecture Overview (Wave 5A)

- **`jeo-host`** (`jeo-bot host serve`): Trusted host authority listening on `$JEO_BOT_HOME/run/jeo-host.sock` (`0600` in `0700` dir, symlink-refusing) with kernel peer credential verification (`SO_PEERCRED` on Linux / `LOCAL_PEERCRED`+`LOCAL_PEERPID` on macOS) and the 10th Rattle-mirrored FSM (`peer_acl_fsm`).
- **`jeo-cell`** (`jeo-bot cell run`): Untrusted runtime child executed under `SandboxDriver` with scrubbed environment containing only `JEO_HOST_UDS`, ephemeral `JEO_CELL_TOKEN`, and `JEO_CELL_ROLE` — zero host secrets.
- **Reverse-Proxy Separation**: Web UI/API routes can optionally trust loopback proxy headers (`--trust-proxy-loopback` for Caddy OIDC/Passkey `X-Forwarded-User` or Tailscale Serve `Tailscale-User-Login`). This flag is **strictly disabled by default**, rejected on non-loopback binds, and webhook/channel ingress routes (`/v1/webhooks/*`, `/v1/channels/*`) always strip proxy identity headers and require HMAC/Ed25519 signatures.

## 2. Tailscale-First (Zero Public Ports)

```sh
# Start jeo-bot strictly on loopback with Tailscale identity trust enabled
jeo-bot serve --ui --host 127.0.0.1 --port 4789 --trust-proxy-loopback

# Expose privately to your tailnet via Tailscale Serve
tailscale serve https / http://127.0.0.1:4789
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

## 4. At-Rest Encryption Options

1. **Encrypted Backups (default build, zero extra deps)**:
   ```sh
   JEO_BKP_PASS="$(openssl rand -base64 24)" jeo-bot backup create --out backup.jeobkp.enc --encrypt --passphrase-env JEO_BKP_PASS
   JEO_BKP_PASS="..." jeo-bot backup verify backup.jeobkp.enc --passphrase-env JEO_BKP_PASS
   ```
2. **Feature-Gated SQLCipher (`--features sqlcipher`)**:
   ```sh
   cargo build --release --locked --bin jeo-bot --features sqlcipher
   jeo-bot db status --json
   JEO_DB_PASS="..." jeo-bot db encrypt --passphrase-env JEO_DB_PASS --out /var/lib/jeo-bot/state.enc.db
   ```
3. **Linux LUKS2 Full-Volume Encryption**:
   ```sh
   # Dry-run plan first:
   ./deploy/luks-setup.sh --device /dev/sdb --mount /var/lib/jeo-bot
   ```

## 5. Systemd / Launchd Service Units

- Linux: `deploy/systemd/jeo-host.service` and `deploy/systemd/jeo-cell@.service`
- macOS: `deploy/launchd/com.jeobot.host.plist`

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
