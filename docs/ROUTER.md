# Smart Router, Auto-Fallback, `jeo-bot setup` & Compatible Proxy

`jeo-bot` includes a zero-`unsafe`, env-var-only **Smart Router** (`provider = "router"`), guided **`jeo-bot setup`** wizard, circuit-breaker auto-fallback engine, and **OpenAI / Anthropic compatible HTTP proxy** served on `jeo-bot serve`.

[English](./ROUTER.md) · [한국어](./ROUTER.ko.md)

## Architecture

```mermaid
flowchart TD
    Clients["CLI / Rooms / Scheduler / Channels / OpenAI & Anthropic SDK (text chat)"] --> Entry["ask|room|schedule|channel or /v1/chat/completions /v1/messages"]
    Entry --> Auth["Bearer / x-api-key ct_eq + Origin CSRF + Rate Limit + 1 MiB Cap + 16-slot Proxy Cap"]
    Auth --> Classify["Zero-LLM Task Classifier (Fast | Balanced | Coding | Reasoning)"]
    Classify --> Rank["Strategy Ranker (task_auto | priority | cost | local_first)"]
    Rank --> CB["Circuit Breaker (router_health, threshold=3, cooldown=60s)"]
    CB --> Chain["Fallback Chain (max_fallback_hops=5, 120s default + per-hop budget)"]
    Chain --> P1["claude-cli / anthropic"]
    Chain --> P2["openai / gemini / openrouter"]
    Chain --> P3["ollama (loopback only)"]
    Chain --> Audit["Metadata-only router_audit (BEGIN IMMEDIATE, zero secrets)"]
```

## Policy Constants (Mirrored with Rattle Specs)

| Constant | Value | Purpose |
|---|---:|---|
| `MAX_ROUTER_FALLBACK_HOPS` | `5` | Maximum upstream route attempts per request |
| `ROUTER_CIRCUIT_BREAKER_THRESHOLD` | `3` | Consecutive failures before tripping cooldown |
| `ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS` | `60` | Default cooldown duration after tripping |
| `MAX_PROXY_REQUEST_BODY_BYTES` | `1048576` | 1 MiB proxy payload cap (`413` slot-released 1 s drain) |
| `MAX_PROXY_MESSAGES` | `128` | Maximum messages accepted per proxy request |

> Note: Static parity is checked by `node scripts/check-rattle-parity.mjs`. Formal `rattle`/`antt` proof checking requires x86-64 Linux + Bazel (`rattleCompilerExecuted: false` on `arm64`).

## Quickstart with `jeo-bot setup`

### Interactive Wizard (TTY)

```bash
jeo-bot setup
```

The wizard performs safe boolean-only local detection (`claude auth status`, presence of `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`, `OPENROUTER_API_KEY`, optional Ollama loopback probe, and Discord/Slack env presence — never printing secret values), then guides you through:

1. Initializing `$JEO_BOT_HOME` (`~/.jeo-bot`).
2. Selecting routing strategy (`task_auto`, `priority`, `cost`, `local_first`) and primary/fallback providers.
3. Optionally creating a default `router`-backed readonly secretary bot.
4. Optionally binding a Discord or Slack channel using env-var names only.
5. Writing atomic `0600` `$JEO_BOT_HOME/router.json` and printing ready-to-run `ask` and `serve` export snippets.

### Non-Interactive & Read-Only Dry-Run

> Note: `jeo-bot setup` requires an interactive TTY unless you pass `--yes` / `--non-interactive` (or `--dry-run` to preview), and requires `--force` to overwrite an existing `router.json`.

```bash
# Preview detection and planned config without writing any files
jeo-bot setup --non-interactive --dry-run --json

# Apply in CI or scripts
jeo-bot setup --non-interactive --yes \
  --strategy task_auto \
  --providers claude-cli,anthropic,openai,gemini \
  --default-bot secretary \
  --json
```

## Managing Routes with `jeo-bot router`

```bash
jeo-bot router init --strategy task_auto --providers claude-cli,openai,gemini --force
jeo-bot router show --json

# Add a route (env-var names only; official HTTPS hosts or loopback Ollama only)
jeo-bot router add --provider openai --model gpt-4o-mini \
  --profile fast --profile cheap --priority 20 --cost low \
  --api-key-env OPENAI_API_KEY --max-context 128000 --cooldown-secs 60

# Inspect ranked routing decision without mutating health or audit tables
jeo-bot router test --prompt "Refactor this rust fn" --profile coding --dry-run --json

# Check live availability, circuit-breaker cooldowns, and fallback counts
jeo-bot router status --json

# Reset health / cooldown counters
jeo-bot router reset-health --provider openai
jeo-bot router remove --provider openai --model gpt-4o-mini
```

### Routing Across CLI, Rooms, Schedules & Channels

```bash
jeo-bot ask secretary "Refactor this parser" --provider router --profile coding --dry-run --json
jeo-bot doctor --json   # includes router_configured and router_available_routes
```

> Note: `--model` cannot be combined with `--provider router`; select a profile with `--profile <default|fast|coding|reasoning|cheap|local>` or pass an explicit `--provider <name> --model <model>`. When using `claude-cli`, `max_tokens` and `temperature` are ignored by the CLI adapter.

All `--json` outputs include non-secret `router_trace` (`selected_provider`, `selected_model`, `profile`, `task_kind`, `strategy`, `fallback_attempts`, `fallback_used`, `latency_ms`, `attempts`).

## Auto-Fallback & Circuit Breaker Behavior

- **Failover triggers**: HTTP `429`, `408`, `402`, `404`, `500`, `502`, `503`, `504`, `529`, `401`, `403`, timeouts, transport/connection errors, and Claude CLI quota/billing/limit/API/connection errors (`You've hit your limit`, `usage limit reached`, `5-hour limit`, `Credit balance is too low`, `quota exceeded`, `insufficient_quota`, `API Error: 500/502/503/504/529`, `internal server error`, `overloaded`, `Connection error`, `ECONNREFUSED`, `ECONNRESET`, `ETIMEDOUT`, `fetch failed`, rate-limit, and auth errors). Error classification runs **before** secret redaction so lines containing API keys still fail over without leaking secrets.
- **Deterministic `400` bad request**: Never blindly retried. Only falls over when the error indicates context/token-limit overflow **and** a later route offers strictly higher `max_context_tokens`.
- **Circuit breaker**: After `ROUTER_CIRCUIT_BREAKER_THRESHOLD` (`3`) consecutive failures, a route enters cooldown for `cooldown_secs` (default `60`). Cooling routes are skipped; only if **every** available route is cooling down does the router pick the earliest-expiring route. A single success resets the failure streak and clears cooldown. Explicit `<provider>/<model>` proxy requests also respect disabled routes, honor cooldown, and update `router_health` and `router_audit`.
- **Timeout defaults & per-hop deadline budgeting**: Total timeout defaults to **`120 s`** (matching `claude-cli`'s default), configurable via `default_timeout_secs` in `router.json`, `JEO_BOT_ROUTER_TIMEOUT_SECS` env override, or explicit `--timeout-secs`. When more than one hop remains, each non-final hop is capped at 50% of remaining time (at least `250 ms`) so a hung primary fails over on the first request without starving fallbacks, up to `MAX_ROUTER_FALLBACK_HOPS` (`5`).
- **Persistence**: `router_health` and bounded metadata-only `router_audit` (zero prompt bodies or raw secrets) update inside `BEGIN IMMEDIATE` with `PRAGMA secure_delete = ON`. `router.json` mutations (`setup`, `router init|add|remove`) are serialized under a `router-config` lease.

## Security Model

- **Env-var-only secrets**: `router.json` and SQLite never store raw API keys. Every `api_key_env` must match `^[A-Z][A-Z0-9_]{1,63}$`, and rejected secret values are never echoed.
- **Strict SSRF host pinning**: Cloud providers must use `https://` with exact official hosts (`api.anthropic.com`, `api.openai.com`, `generativelanguage.googleapis.com`, `openrouter.ai`), no explicit port, no IP literal, and no userinfo (`@`). `ollama` is pinned to exact loopback (`127.0.0.1`, `localhost`, `::1`), blocking metadata IPs such as `169.254.169.254`.
- **Proxy auth isolation**: `serve` verifies `Authorization: Bearer <token>` or `x-api-key: <token>` in constant time (`ct_eq`). Mismatched dual headers fail closed (`401`). The proxy token is **never** forwarded upstream.
- **Redaction**: Error payloads and audit records pass through `env_filter::redact_secrets`.

## OpenAI & Anthropic Compatible Text-Only Chat Proxy (`jeo-bot serve`)

> **Scope & streaming note**: This is a **text-only OpenAI/Anthropic chat proxy**. Non-empty `tools`, `functions`, `tool_choice` / `function_call` (other than `"none"`), `tool` / `function` message roles, and non-text content blocks (`image`, `image_url`, `document`, `tool_use`, `tool_result`, etc.) fail closed with HTTP `400` (`unsupported_feature` / `invalid_request_error`). Multi-turn conversation history is forwarded across HTTP providers and serialized with escaped role fences for `claude-cli`. Setting `stream: true` emits valid **buffered SSE** (a single text delta after the upstream turn completes, not token-by-token streaming or keep-alive heartbeats). Concurrent LLM completion requests (`POST /v1/chat/completions`, `POST /v1/messages`) are capped at `16` slots out of `32` `MAX_CONNS` (returning `503` with a slot-released `1 s` bounded drain when full) so slow completions never starve `GET /v1/models`, `GET /v1/router/status`, `/healthz`, or signed Discord/Slack webhooks.

Start the loopback proxy:

```bash
jeo-bot serve --host 127.0.0.1 --port 7878
TOKEN="$(cat ~/.jeo-bot/daemon.token)"
```

Supported virtual `model` values:
- `router`, `router:default`, `router:fast`, `router:coding`, `router:reasoning`, `router:cheap`, `router:local`
- `bot:<slug>` (routes through that bot's persona, Core/Recall memory, and skills)
- `<provider>/<model>` (e.g., `openai/gpt-4o-mini`, `openrouter/anthropic/claude-3.5-sonnet`)

Responses include `X-Jeo-Provider`, `X-Jeo-Model`, and `X-Jeo-Fallbacks` headers.

### `curl` Examples

```bash
# List models (virtual profiles + configured routes + bot:<slug>)
curl -fsS http://127.0.0.1:7878/v1/models \
  -H "Authorization: Bearer $TOKEN"

# Router health & fallback stats (boolean availability only)
curl -fsS http://127.0.0.1:7878/v1/router/status \
  -H "Authorization: Bearer $TOKEN"

# OpenAI compatible JSON
curl -fsS http://127.0.0.1:7878/v1/chat/completions \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:coding","messages":[{"role":"user","content":"Explain Result in Rust"}]}'

# OpenAI compatible SSE stream
curl -N http://127.0.0.1:7878/v1/chat/completions \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:fast","stream":true,"messages":[{"role":"user","content":"Hi"}]}'

# Anthropic compatible JSON (x-api-key header)
curl -fsS http://127.0.0.1:7878/v1/messages \
  -H "x-api-key: $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:reasoning","max_tokens":512,"system":"Be concise.","messages":[{"role":"user","content":"Compare WAL vs rollback journal"}]}'

# Anthropic compatible SSE stream
curl -N http://127.0.0.1:7878/v1/messages \
  -H "x-api-key: $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router","stream":true,"messages":[{"role":"user","content":"Ping"}]}'
```

### OpenAI SDK (Node / Python)

```js
import OpenAI from "openai";
const client = new OpenAI({
  baseURL: "http://127.0.0.1:7878/v1",
  apiKey: process.env.JEO_BOT_TOKEN,
});
const res = await client.chat.completions.create({
  model: "router:coding",
  messages: [{ role: "user", content: "Review this SQL query" }],
});
console.log(res.choices[0].message.content);
```

```python
from openai import OpenAI
client = OpenAI(base_url="http://127.0.0.1:7878/v1", api_key=TOKEN)
resp = client.chat.completions.create(
    model="router:fast",
    messages=[{"role": "user", "content": "Hello"}],
)
print(resp.choices[0].message.content)
```

### Anthropic SDK & Text-Only CLI Usage

```python
import anthropic
client = anthropic.Anthropic(base_url="http://127.0.0.1:7878", api_key=TOKEN)
msg = client.messages.create(
    model="router:reasoning",
    max_tokens=512,
    messages=[{"role": "user", "content": "Outline a threat model"}],
)
print(msg.content[0].text)
```

> Full tool-using coding-agent workflows (file editing/reading via `tools`) are **not** supported through this text-only proxy and return HTTP `400` (`unsupported_feature`). Use `jeo-bot` directly or a tool-capable endpoint for agentic tool calls.
