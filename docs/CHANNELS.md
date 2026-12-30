# Discord & Slack Channels

`JeoBts` supports first-class **Discord** and **Slack** channel integrations across outbound messaging, local polling bridges, scheduler deliveries, and signed HTTP webhook ingress on `jbs serve` — while preserving `#![forbid(unsafe_code)]`, lean blocking dependencies, and env-var-only secret hygiene.

[English](./CHANNELS.md) · [한국어](./CHANNELS.ko.md)

## Quick Overview

| Mode | Discord | Slack |
|---|---|---|
| Outbound Webhook | `https://discord.com/api/webhooks/...` or `discordapp.com` | `https://hooks.slack.com/services/...` |
| Outbound Bot / Web API | `POST /api/v10/channels/{channel_id}/messages` (`Authorization: Bot`) | `POST /api/chat.postMessage` (`Authorization: Bearer`, checks `"ok": true`) |
| Local Polling (`channel listen`) | `GET /api/v10/channels/{channel_id}/messages?after={cursor}` | `GET /api/conversations.history?channel={channel_id}&oldest={cursor}` |
| Signed HTTP Ingress (`jbs serve`) | `POST /v1/channels/discord/interactions` (Ed25519) | `POST /v1/channels/slack/events` (HMAC-SHA256) |
| Scheduler Delivery | `--delivery discord --channel <name>` or `--webhook-env ENV` | `--delivery slack --channel <name>` or `--webhook-env ENV` |

## Secret Model: Env-Var Names Only

`JeoBts` **never** stores raw tokens, webhook URLs, signing secrets, or Ed25519 keys in SQLite or JSON. Every secret flag accepts **only** an environment variable name matching `^[A-Z][A-Z0-9_]{1,63}$`. Raw values (`xoxb-...`, `https://...`, Discord dot-separated tokens, 64-char hex keys) are rejected immediately with an actionable error.

`channel list` and `channel show` expose only the configured env-var **names** and boolean status (`set` / `missing`), never values.

All `DISCORD_*`, `SLACK_*`, `TELEGRAM_*`, and linker-injection variables are excluded from `build_bot_child_env`, so LLM/MCP child processes never receive messaging credentials.

The [background service](./HOSTING.md#variables-for-the-service) does not see the variables of your shell. Write them into `~/.jeo-bot/service.env` instead. `JeoBts` reads this file only when it runs as the service.

## Who May Use Which Agent

Anybody in a Discord or Slack channel can write to your bot. `JeoBts` therefore treats every message from a channel as written by a stranger, also when you typed it there yourself.

**Channel messages reach only agents without tools.** Some agents can read files on your computer while they answer. A stranger could ask such an agent for your private files, so channel messages never get there.

| Agent or provider of the bot | Answers channel messages |
|---|---|
| `claude`, `pi`, `jeo` | Yes, with their tools switched off |
| API providers (`openai`, `anthropic`, `gemini` API, `openrouter`) and local ones (`ollama`, `llama-cpp`, `vllm`) | Yes |
| `codex`, `agy`, `gemini` CLI, `opencode` | No, because they can read files while they answer |

- **A bot that uses the router** skips the routes that are not allowed and takes the next allowed one.
- **A bot that is set to one of the refused agents** cannot answer a channel. `jbs channel add`, `jbs channel listen`, `jbs edit` and the channel card in the Web UI warn you before the first message arrives. The settings are saved in any case. While listening, a message that such a bot cannot answer is skipped after three tries. Signed webhooks answer `503`. Give the bot `claude`, `pi`, `jeo` or an API provider, or connect another bot:

  ```bash
  jbs edit secretary --agent claude
  ```

- **Signed webhooks need a bot with a fixed AI.** Discord and Slack want an answer within seconds, so there `JeoBts` does not look for a signed-in agent by itself, as it does when it polls. Set the bot to `claude`, `pi`, `jeo` or an API provider as above. The router, or an API key in the environment of `jbs serve`, also works.
- **A channel that only sends** (just a webhook address) gives no warning, because no bot answers there.

**Channel users can never confirm anything.** Work that changes files waits for you in **Tasks & Queue** or `jbs tasks list`. Its title starts with `[channel]`, and the card shows the whole text, word for word as the agent gets it. Only your home folder is written as `~`. Read it to the end before you choose **Proceed as requested**: a stranger may have written it.

**The mark stays when you go on.** Your own message carries `[channel]` too if the conversation before it contains text from a channel, and so does every part of a team run that you start this way. The agent sees who wrote the earlier text and is told not to follow instructions in it. A model can still get this wrong, so read these cards just as carefully. Messages that still wait for your answer, or that you cancelled, are left out of the conversation. In the Web UI, a new message follows a channel task only if you choose **Reply** on it.

**Hidden characters are removed when a message arrives.** These are control characters, characters that change the direction of text, and most invisible ones. The visible words stay. This cleaned text is what `JeoBts` stores, shows and gives to the agent.

**Channel messages never start team work.** The bot of the channel answers alone, also if it is the host of your [team](./WEB_UI.md#team-page).

### Your own messages

What you write in the Web UI counts as yours, so the bot may use every agent there:

- **Chat & Rooms**, with a Discord or Slack session open: the bot answers you in the Web UI. Nothing is posted to the channel.
- **Ask the bot** on the card of such a session takes your text there.
- **Post to channel** on the same card posts your text to the channel as it is. The bot is not asked.
- **Answer new messages** on the same card fetches new channel messages once and lets the bot answer them in the channel. The first time, it only marks where to start: older messages get no answer. The messages still count as written by strangers.

Programs can ask the bot as you and post its answer to the channel: `POST /api/ui/sessions/<id>/dispatch` with `"action": "ask_and_send"`. Everybody in the channel can read that answer.

## Setup Examples

### Discord (Webhook + Bot Polling + Interactions Ingress)

```bash
export DISCORD_WEBHOOK_URL="https://discord.com/api/webhooks/<id>/<token>"
export DISCORD_BOT_TOKEN="<bot-token>"
export DISCORD_PUBLIC_KEY="<64-hex-ed25519-public-key>"

jbs channel add ops-discord \
  --kind discord \
  --bot secretary \
  --webhook-env DISCORD_WEBHOOK_URL \
  --token-env DISCORD_BOT_TOKEN \
  --public-key-env DISCORD_PUBLIC_KEY \
  --channel-id 123456789012345678 \
  --allowed-channels 123456789012345678 \
  --allowed-users 987654321098765432 \
  --require-mention

jbs channel show ops-discord
jbs channel test ops-discord --dry-run --json
jbs channel send ops-discord --message "Release checklist ready"
```

### Slack (Webhook + Web API Polling + Events Ingress)

```bash
export SLACK_WEBHOOK_URL="https://hooks.slack.com/services/<T>/<B>/<X>"
export SLACK_BOT_TOKEN="xoxb-<token>"
export SLACK_SIGNING_SECRET="<signing-secret>"

jbs channel add ops-slack \
  --kind slack \
  --bot secretary \
  --webhook-env SLACK_WEBHOOK_URL \
  --token-env SLACK_BOT_TOKEN \
  --signing-secret-env SLACK_SIGNING_SECRET \
  --channel-id C01234567 \
  --allowed-channels C01234567 \
  --allowed-users U01234567 \
  --require-mention

jbs channel show ops-slack
jbs channel test ops-slack --dry-run --json
jbs channel send ops-slack --message "Daily brief" --thread-ts 1700000000.000100
```

`--require-mention` skips messages without an `@mention`. It does not check who is mentioned: a message to a colleague counts too. To limit who can write to the bot, use `--allowed-users`.

## Local Polling vs. Signed Webhook Ingress

Choose **local polling** (`jbs channel listen`) when running locally behind NAT/firewall with no public endpoint. Choose **signed webhook ingress** (`jbs serve`) when exposing `POST /v1/channels/slack/events` or `POST /v1/channels/discord/interactions` behind a TLS reverse proxy or tunnel. `jbs ui` accepts the same two webhook addresses, also on the public address that you set in [Devices & hosting](./HOSTING.md#2-make-it-reachable).

| Aspect | Local Polling (`channel listen`) | Signed HTTP Ingress (`jbs serve`) |
|---|---|---|
| Public endpoint required | No | Yes (behind TLS terminator) |
| Replay / dedupe | `channel_cursors` (empty channel seeds sentinel `"0"` / `"0.0"` so the first new message is answered; non-empty seeds latest ID/ts) + `channel_events` (`BEGIN IMMEDIATE`; cursor advances only after turn + reply succeed so failed turns retry; `--dry-run` is read-only) | `±300s` timestamp window + `channel_events` dedupe (Slack dual-key `event_id` + `slack_msg:{channel}:{ts}`) |
| Bot-loop suppression | Skips `author.bot`, `bot_id`, `subtype == "bot_message"` | Same checks before dispatching |
| Slack threads | Also follows threads in which the bot answered: up to 20 threads, until 7 days after the last message | Every event that Slack sends |
| Minimum interval / errors | `CHANNEL_POLL_MIN_INTERVAL_SECS = 5`; transient multi-poll errors warn, sleep & retry (`--once` returns error) | Event-driven; bounded worker pool (`8` workers, queue `64`, FIFO serialized per room, panic-guarded via `catch_unwind`) |
| Body size / timeout | N/A (outbound GET) | `MAX_CHANNEL_WEBHOOK_BODY_BYTES = 262144` (256 KiB, `413`/`501` slot-released `1 s` drain deadline), `10 s` total request read deadline (`408`) |
| Reply behavior | Discord `message_reference`; Slack in-thread `thread_ts` | Discord flushes `type: 5` (< 3 s) before releasing worker, then `PATCH .../messages/@original` / overflow `POST` / `DELETE` on `NO_REPLY` / sanitized failure `PATCH` on error; Slack flushes `200 {"ok": true, "accepted": true}` (< 3 s) before releasing worker, then `chat.postMessage` reply or sanitized failure notice |

The first check of a channel only marks where to start. Older messages get no answer.

```bash
# Local polling bridge (single poll dry-run or continuous loop)
jbs channel listen ops-discord --once --interval-secs 5 --dry-run --json
jbs channel listen ops-slack --interval-secs 10 --max-polls 12 --provider claude-cli

# Scheduler delivery via channel name or env-var name
jbs schedule add --bot secretary --name daily-slack --cron "0 9 * * 1-5" \
  --prompt "Morning brief" --delivery slack --channel ops-slack
jbs schedule add --bot secretary --name daily-discord --every-ms 60000 \
  --prompt "Health summary" --delivery discord --webhook-env DISCORD_WEBHOOK_URL
```

## Stopping

| You stop | What happens |
|---|---|
| **Stop Polling** on the channel card in the Web UI | The listener ends after its current step. The Web UI keeps running. |
| `jbs ui` or `jbs serve` with `Ctrl+C` or `SIGTERM`, or `jbs service stop` on macOS and Linux | No new requests are accepted. Listeners and webhook answers in progress get up to 10 seconds to finish. After that their agents are stopped. |
| `jbs channel listen` with `Ctrl+C` | It ends at once. |
| `Ctrl+C` or `jbs service stop` on Windows, a second `Ctrl+C`, or a crash | It ends at once. |

What happens to a message that was not answered in time depends on how it came in:

- **Polling:** the message is not marked as done, so the next listener reads it again and answers it.
- **Signed webhooks:** the answer is lost. Discord or Slack already got `200` and does not send the message again. Ask again in the channel.

The Web UI can start the same listeners again after a restart: turn on **Listen to the same channels again after a restart** under [Devices & hosting](./HOSTING.md#schedules-and-channels-in-the-background).

## Rooms

If the channel is connected to a room (`--room`), several bots can answer one message. When the bot of the channel cannot answer and others can, their answers are posted, followed by a line such as `[secretary] (could not answer this message)`. If the message is tried again, only the bots that failed are asked again.

**Once a Discord or Slack user has written in a room, only agents without tools answer there**, also when you post. The bots read the messages before yours, and a stranger's text could tell an agent with tools to read your files. To ask such an agent, use a direct chat or another room.

## Inbound & Outbound Sequence

![What happens to a message from Discord or Slack: limits, signature, is it for this bot, seen before, confirm at once, answer](./assets/diagram-channel-webhook-flow.svg)

## Security Model

1. **SSRF Host Pinning (fail-closed)**:
   - Discord webhooks: strictly `https://discord.com/api/webhooks/<id>/<token>` or `https://discordapp.com/api/webhooks/<id>/<token>`.
   - Discord Bot API: strictly `https://discord.com/api/v10/...`.
   - Slack webhooks: strictly `https://hooks.slack.com/services/<T>/<B>/<X>`.
   - Slack Web API: strictly `https://slack.com/api/...`.
   - Rejects `http://`, userinfo (`@`), explicit ports, IP literals, loopback/private IPs, fragments, backslashes, dot-traversal (`..`), and HTTP redirects (`redirects(0)`). Local mock URLs are restricted strictly to internal `#[cfg(test)]` helpers and cannot be enabled via CLI flags or environment variables.
2. **Pre-Parse Cryptographic Verification**:
   - **Slack**: Pure-Rust FIPS 180-4 SHA-256 + RFC 2104 HMAC-SHA256 compared via constant-time `ct_eq` over `v0:{ts}:{raw_body}` within `±300s` (`WEBHOOK_REPLAY_WINDOW_SECS`).
   - **Discord**: Audited `ed25519-dalek` v2 `verify_strict` over `{ts_bytes}{raw_body}` within `±300s`.
   - Both run **before** `serde_json::from_slice` and fail closed with `401` if missing, expired, malformed, or unconfigured.
3. **Outbound Safety**:
   - Every outbound message (including `--dry-run` previews) passes through `redact_secrets`, which also redacts Slack (`hooks.slack.com/services/...`) and Discord (`discord.com`, `discordapp.com`, `ptb.discord.com`, `canary.discord.com`, `ptb.discordapp.com`, `canary.discordapp.com`, including `/api/v<N>/webhooks/...`) webhook URLs.
   - UTF-8 char-boundary safe chunking (Korean Hangul & emoji safe): `DISCORD_MAX_MESSAGE_CHARS = 2000`, `SLACK_MAX_MESSAGE_CHARS = 3500`.
   - Mention neutralization: Discord payloads always include `"allowed_mentions": { "parse": [] }`; Slack payloads escape `<!everyone>`, `<!channel>`, `<!here>`, `<!group>`, and `<!subteam^...>` (including labeled forms) to `&lt;!...&gt;` without invisible zero-width unicode.
   - Quiet replies (`NO_REPLY`) delete the deferred Discord placeholder via `DELETE .../messages/@original` instead of emitting literal `NO_REPLY`.
   - Bounded `429 Retry-After` handling (max 3 retries; each wait is capped at 5 s when sending and 60 s when polling).
4. **HTTP Smuggling, Deadlines & Abuse Defenses**:
   - `Transfer-Encoding` rejected (`501`), duplicate `Host` / `Authorization` / `Content-Length` / signature headers rejected (`400`), browser `Origin` headers rejected (`403`, missing `Origin` allowed for webhook servers), `256 KiB` body cap (`413`), and a `10 s` total request read deadline (`408`) across request headers and body.
   - For unread-body rejections (`413` and `501`), the server writes the response, shuts down the write half, **releases the `MAX_CONNS` slot immediately**, and drains up to `512 KiB` under a separate **`1 s` total post-rejection drain deadline** (per-read timeout capped at remaining time / `100 ms`), preventing slow-trickle slot exhaustion while reliably delivering `413`/`501`.
   - Rate limiting isolates unauthenticated / invalid-signature traffic from verified signed webhooks and bearer-authenticated traffic so unsigned floods from the same IP never cause valid Slack/Discord webhooks to hit `429`.
   - Fail-closed channel selection: when `--channel-id` is set and `allowed_channels` is empty, ingress accepts only that `channel_id` and never falls back to another channel config. Live ingress with no configured provider fails closed with `503 no_provider_configured`.
   - Env-var validation errors never echo back rejected secret-like values.
5. **Deferred 3-Second Compliance, Per-Room Ordering & Panic Safety (Discord & Slack)**:
   - Both platforms require an HTTP acknowledgment within **3 seconds**. `jbs serve` validates signature, allowlists, live provider availability, and deduplication synchronously, then queues work on a bounded background pool (`8` workers, queue capacity `64`; returns `503` and releases the dedupe claim if full).
   - Jobs sharing a `room_id` execute strictly **FIFO (serialized per room)** inside the worker pool so room bursts do not time out fighting for the bot lease, and worker threads wrap every job in `std::panic::catch_unwind` (logging a redacted message) so a panic never kills a pool thread or stalls a room queue.
   - The immediate HTTP `200` ACK (`type: 5` on Discord, `{"ok": true, "accepted": true}` on Slack) is **written and flushed to the socket before the background worker gate is released**, ensuring follow-up `PATCH`/`POST`/`DELETE` callbacks never race ahead of `type: 5`.
   - **Discord**: validates `application_id` (`^[0-9]{1,32}$`) and `token` (`^[A-Za-z0-9._-]{1,256}$`), flushes `200 {"type": 5}`, then executes `PATCH /api/v10/webhooks/{application_id}/{token}/messages/@original` (+ overflow `POST` chunks beyond 2,000 chars, or `DELETE .../messages/@original` on `NO_REPLY`).
   - **Slack**: `url_verification` stays synchronous; `event_callback` deduplicates on both `event_id` and `slack_msg:{channel}:{ts}`, flushes `200 {"ok": true, "accepted": true}`, then posts the reply in-thread via `chat.postMessage`.
   - Because the platform already received HTTP `200`, it will **not** retry an acknowledged turn that later fails in the background; instead, `jbs serve` releases the local `channel_events` claim, writes a redacted `ingress_error` audit entry, and posts a **short sanitized failure notice** back to the user (`PATCH .../messages/@original` on Discord or in-thread `chat.postMessage` on Slack).
   - **Stopping during an answer**: see [Stopping](#stopping).
6. **Fail-Closed Bot Removal & Scheduled Delivery Validation**:
   - `jbs rm <bot>` refuses to delete a bot while any channel still references it; remove the referencing channel first via `jbs channel remove <name>`.
   - `jbs schedule add --delivery discord|slack` rejects missing target/channel configurations at CLI/store validation time.
7. **Rattle Policy Parity**:
   - The 5 channel policy constants (`DISCORD_MAX_MESSAGE_CHARS`, `SLACK_MAX_MESSAGE_CHARS`, `WEBHOOK_REPLAY_WINDOW_SECS`, `CHANNEL_POLL_MIN_INTERVAL_SECS`, `MAX_CHANNEL_WEBHOOK_BODY_BYTES`) are mirrored between `rattle/crates/policy_gate` and `crates/jeo-bot-policy` and checked by `node scripts/check-rattle-parity.mjs`. As on other Apple Silicon (`arm64`) hosts, formal `rattle`/`antt` proof compilation is **not executed** here (`rattleCompilerExecuted: false`).

## CLI Reference

```text
jbs channel add <name> --kind discord|slack --bot <slug>
  [--room <room-id>] [--webhook-env ENV] [--token-env ENV]
  [--signing-secret-env ENV] [--public-key-env ENV] [--channel-id ID]
  [--allowed-channels CSV] [--allowed-users CSV]
  [--require-mention | --no-require-mention] [--json]
jbs channel list [--json]
jbs channel show <name> [--json]
jbs channel remove <name> [--json]
jbs channel test <name> [--message '...'] [--dry-run] [--json]
jbs channel send <name> --message '...' [--thread-ts TS] [--dry-run] [--json]
jbs channel listen <name> [--once] [--interval-secs N] [--max-polls N]
  [--dry-run] [--provider ...] [--model ...] [--json]
```

All `channel` subcommands enforce strict flag validation and exit non-zero on unknown options.
