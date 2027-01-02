# Cloud / Hybrid Architecture for Self-Evolving JeoBts

[English](./CLOUD_HYBRID.md) · [한국어](./CLOUD_HYBRID.ko.md)

> **Status**: Architecture design & security contract (not yet wired as a remote relay runtime). Current shipped builds run strictly on a single host with loopback-only JEV endpoints and Tailscale Serve mobile access. See [Self-Evolving Architecture](./SELF_EVOLVING.md) and [Hosting](./HOSTING.md).
>
> **Formal Verification Honesty**: `rattleCompilerExecuted: false` on macOS `arm64`. Static parity between `rattle/crates/*` and `crates/jeo-bot-policy` is checked by `node scripts/check-rattle-parity.mjs`; machine-checked `rattle`/`antt` proofs require x86-64 Linux + Bazel.

This document specifies how JeoBts extends its local self-evolving loop into a **cloud / hybrid deployment** without breaking its lean dependency budget (`ureq` only, no `tokio`/`reqwest`/`hyper`/`axum`), `#![forbid(unsafe_code)]`, loopback-first safety posture, or privacy boundaries.

## 1. Dual Role: Router + Worker Across Local Host & Cloud Node

A hybrid JeoBts deployment separates lightweight **coordination / routing** from **execution / local inference**:

| Role | Typical placement | Responsibilities | Owns / stores |
| --- | --- | --- | --- |
| **Local Host (Primary Owner)** | Mac, Windows PC, or Linux workstation | Full owner authority, interactive CLI/UI, local workspace file edits, local `state.db` + `kg.db`, optional local System-1 daemons (`qev-gateway`, `bge-m3-embed`, `bge-reranker-v2-m3`) | Authoritative `state.db` (`user_version = 11`), `kg.db` (`user_version = 1`), `daemon.token`, provider API keys |
| **Cloud Node (Relay / Worker)** | Private VPS / tailnet node (never exposed via Funnel) | Always-on outbound-friendly control-plane relay, remote team/workspace bot worker execution, visual monitoring surface, queued P2 evaluation offloading (redacted payloads only) | Ephemeral relay queue, scoped session tokens, synced team/workspace specs, redacted telemetry snapshots |

Both nodes can act as **Router** (dispatching work via policy + optional JEV `route-model` / `route-worker`) or **Worker** (executing a leased task under `bot_leases.lease_epoch`), with strict lease fencing so a disconnected node cannot overwrite newer state.

## 2. Team-Level & Workspace-Level Bot Specialization Sync

To keep specialized bots consistent across local and cloud nodes without leaking raw secrets or full local paths:

- **Team-level specialization** syncs declarative manifests: bot slug, role description, routing keywords, allowed tool classes, thinking caps (`session > bot > global`), and team JEV mode (`off | watch | assist | strict`).
- **Workspace-level specialization** binds a bot's active skills (`SKILL.md` + `content_sha256`), repo-scoped code index metadata, and policy overlays to a logical workspace ID rather than a raw absolute filesystem path (paired/remote devices see shortened paths such as `~/notes` or `.../project`).
- **Conflict resolution**: deterministic `lease_epoch` + SHA-256 content digest. Missing or mismatched `content_sha256` fails closed during sync and skill approval.
- **No secret replication**: provider API keys, `~/.jeobts/daemon.token`, and `~/.jeobts/service.env` never cross the sync boundary.

## 3. Visual Monitoring Control Plane & Live Config/Fix Application

The hybrid control plane mirrors the four expert views in the [Web UI](./WEB_UI.md#for-experts) (**Skills**, **Memory**, **Screen control**, **JEV**) over a single cohesive monitoring surface:

- **Read/telemetry stream**: bot-scoped short-WAL-read snapshots (`snapshot.evolve` / `evolve_update`), `jev_shadow_log` comparisons, `jbs team report` metrics, circuit-breaker state, and P2 eval queue depth.
- **Live config & fix application**: changes (e.g., skill quarantine/restore, ontology rollback, JEV mode change, or safe parameter fix) are represented as signed/hashed desired-state proposals with:
  1. Target bot slug and workspace ID
  2. Expected base hash / ontology version
  3. Canonical payload SHA-256 (`canonical_json_string`)
  4. Scoped authorization class (see Section 5)
- **Fail-closed application**: if the local host's current `content_sha256`, `lease_epoch`, or ontology version does not match the proposal's precondition, the host rejects the fix and surfaces the conflict without mutating local files or databases.

## 4. Outbound-Only Pull / Relay Model

JeoBts preserves its lean synchronous HTTP stack and strict network exposure guarantees:

- **Synchronous `ureq` only**: no `tokio`, `reqwest`, `hyper`, or `axum` dependencies are added. Worker/host sync runs as bounded outbound HTTPS pull / long-poll loops (using existing `ureq` + exponential backoff invariants aligned with `policy_gate`).
- **No Tailscale Funnel**: as documented in [HOSTING.md](./HOSTING.md), JeoBts never opens the public internet via `tailscale funnel`. Hybrid traffic stays inside a private tailnet (`tailscale serve`) or an authenticated private HTTPS relay with explicit identity checks.
- **No inbound listener on the local host**: the local host continues listening only on `127.0.0.1` (default port `4789`). A cloud node never dials back into the local workstation's unexposed port; the local host **pulls** pending jobs, remote approvals, and config proposals outbound.
- **CSRF & local-origin guard**: all mutating local `/api/ui/*` routes continue enforcing `X-Jeo-Csrf-Token` and existing `public_origin_forbidden` checks on `/rpc` and `/v1/*`.

## 5. Scoped Remote HITL Evolve Approvals

Today, paired remote devices can converse and confirm tasks, while evolve mutations (`approve`, `restore`, `rollback`) require the local owner computer (see [Your devices](./HOSTING.md#what-a-connected-device-may-do)). The hybrid design introduces **explicitly scoped remote HITL evolve approvals** kept strictly separate from full local-owner settings:

| Capability | Paired Device (default) | Scoped Remote Evolve Approver (opt-in) | Local Owner (`127.0.0.1`) |
| --- | --- | --- | --- |
| Read evolve telemetry, shadow reports, status | Yes | Yes | Yes |
| Approve skill (`skill approve`) | No | **Hash-bound only** (`content_sha256` + `bot` + expiry) | Yes (`--confirm-owner`) |
| Quarantine skill (`skill quarantine`) | No | **Hash-bound only** (pre-state + batch ID) | Yes |
| Rollback ontology (`kg rollback`) | No | **Hash-bound only** (target `version` + snapshot hash) | Yes |
| Retire skill permanently (`skill retire`) | No | No | Yes (`--confirm-owner`) |
| Edit API keys, `jev.json`, Tailscale/relay allowlist, channels, bots, teams | No | No | Yes |

Every remote approval carries a single-use, short-lived, hash-bound receipt covering:
- `action` (`approve` | `quarantine` | `rollback`)
- `bot_slug`, `target_id` (skill name or ontology version)
- `expected_hash` (live on-disk `content_sha256` or snapshot SHA-256)
- `approver_device_id`, `issued_at`, `expires_at`

If the live on-disk file or ontology snapshot changes between proposal creation and execution, the approval is rejected fail-closed.

## 6. Privacy & Redaction Boundary (`state.db` vs `kg.db`, Forget, P2 Queue)

Hybrid sync enforces strict data isolation between local storage and anything leaving the host:

1. **Physical DB split preserved**:
   - `state.db` (`user_version = 11`): tasks, leases, chat sessions, `pending_kg_forget:*` markers, and raw conversational records **stay local**.
   - `kg.db` (`user_version = 1`): entities, episodes, ontology snapshots, FTS5 indexes, and `episodic_turns` **stay local** by default. Only explicitly opted-in, redacted summaries/manifests cross to the cloud node.
2. **`pending_kg_forget` propagation**:
   - `memory forget` writes a durable `pending_kg_forget:*` marker in `state.db` `state_meta` and scrubs `kg.db` (bot-scoped, exact token-boundary matching, including Hangul-prefixed ASCII tokens) before deleting `state.db` rows.
   - In hybrid mode, the same durable tombstone marker is propagated outbound to any cloud relay/worker cache so forgotten facts, redacted eval snapshots, and derived indexes are scrubbed remotely before the marker is cleared.
   - On lock, IO, or relay-ack failure, the forget operation remains pending and fails closed rather than silently acknowledging deletion.
3. **P2 evaluation queue redaction**:
   - Idle-only P2 background evaluations (`P2_EVAL_QUEUE_CAP = 64`) run `sanitize_for_storage_and_display` and strip API keys, tokens, emails, raw prompt text, and absolute user home paths before enqueueing or shipping to a cloud node.
   - `jev_shadow_log` comparisons omit raw request text, matching the shipped `route-worker` behavior in [SELF_EVOLVING.md](./SELF_EVOLVING.md).
4. **No raw CUA / OS GUI injection**:
   - The cloud node never receives OS GUI injection privileges; `cua.enabled` remains `false` by default and local `CuaRiskEvaluator` + `ToolGate` + `LoopGuard` + JEV `P0 enforce` checks remain authoritative on the host.

## 7. `jev_policy.rs` URL Validation & Proposed Rattle Parity Change

### Current Behavior (Unchanged in This Pass)

In `crates/jeo-bot-policy/src/jev_policy.rs`, `validate_jev_backend_url(kind, url)` is intentionally left **strict and untouched** in this pass:

- Cloud backends (`JevBackendKind::Api`, `JevBackendKind::GeminiDecision`) accept **only** exact pinned HTTPS hosts (`api.typesafe.ai`, `generativelanguage.googleapis.com`) with no explicit port, IP literal, userinfo, query, fragment, backslash, percent-encoded separator, or dot-segment traversal.
- Local backends (`LocalQevGateway`, `LocalDirectLlama`, `LocalBgeEmbed`, `LocalBgeReranker`, `Ollama`, `LmStudio`) accept **only** exact loopback hosts (`127.0.0.1`, `localhost`, `::1`).
- Non-HTTP backends (`HarnessSubprocess`, `OfflineFallback`) reject any URL.

Widening `validate_jev_backend_url` before a relay client exists and without a paired `rattle/crates/policy_gate` spec update would weaken a fail-closed SSRF guard prematurely.

### Proposed Opt-In Private / Tailnet HTTPS Allowlist (Future Parity Change)

When the outbound cloud/hybrid relay client is implemented, keep `validate_jev_backend_url` unchanged and add a **separate, explicit opt-in helper** mirrored across `crates/jeo-bot-policy/src/jev_policy.rs` and `rattle/crates/policy_gate`:

```rust
/// Validate an explicit owner-configured private/tailnet HTTPS relay URL.
/// Rejects http://, IP literals, userinfo, queries, fragments, backslashes,
/// percent-encoded separators/dots, path traversal, and any host not matching
/// an entry in `allowed_https_hosts` (exact lowercase hostname match).
pub fn validate_jev_relay_url(
    url: &str,
    allowed_https_hosts: &[String],
) -> Result<(), String>
```

Required invariants for both Rust and `rattle/crates/policy_gate` (plus `specs/*.antt` / `proofs/*.antt` and `scripts/check-rattle-parity.mjs`):

1. `allowed_https_hosts` is empty by default (fail closed — remote relay disabled).
2. Scheme must be strictly `https://` (no `http://` fallback).
3. No userinfo (`@`), query (`?`), fragment (`#`), backslash (`\\`), whitespace/control characters, `%2e`/`%2f`/`%5c`, or `.`/`..` path segments.
4. No IP literals (`169.254.169.254`, RFC 1918 literals, IPv6 literals) or wildcard entries (`*`).
5. Host must match an explicit entry in `allowed_https_hosts` (exact lowercase equality; e.g., `relay.my-tailnet.ts.net`), and any optional port must be explicitly allowlisted or restricted to `443`.
6. Self-verification in `crates/jeo-bot-policy/src/verify.rs` asserts both rejection of unallowlisted hosts and acceptance of exact allowlisted HTTPS hosts.
7. Verification note: after editing `rattle/crates/*` and `crates/jeo-bot-policy`, run `node scripts/check-rattle-parity.mjs` and `cargo test -p jeo-bot-policy`. Static parity checks do **not** replace formal checking: `rattleCompilerExecuted: false` on macOS `arm64`.
