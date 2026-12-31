# Slack and Discord

[English](./CHANNELS.md) · [한국어](./CHANNELS.ko.md)

You can connect a channel of Slack or Discord with one of your bots. People write there, and the bot answers there. JeoBts must be running while it answers.

- [Connect a channel in the page](#connect-a-channel-in-the-page)
- [Who may use which agent](#who-may-use-which-agent): what strangers in a channel can and cannot do
- [Your own messages](#your-own-messages)
- [Connect a channel in the terminal](#connect-a-channel-in-the-terminal), [groups](#groups) and [stopping](#stopping)
- [How it works](#two-ways-to-receive-messages): polling, webhooks and the security model

## Connect a channel in the page

![Adding a Slack channel in Settings: name, channel ID and the name of the token variable. The channel stays "Not connected" until the variable is set](./assets/ui-channels.gif)

### 1. Get a bot token

Slack and Discord call the account that writes for you a bot, too. You create it once in their developer pages:

| | Slack | Discord |
|---|---|---|
| Where | [api.slack.com/apps](https://api.slack.com/apps) | [discord.com/developers/applications](https://discord.com/developers/applications) |
| What it must be allowed to do | `channels:history` (for private channels `groups:history`) and `chat:write` | See the channel, read its history and send messages. Also turn on the "Message Content Intent". |
| Then | Install the app in your workspace and invite it to the channel | Invite the bot to your server |
| What you copy | The bot token, it starts with `xoxb-`, and the ID of the channel | The bot token and the ID of the channel |

### 2. Give the token to JeoBts

You never type a token into the page. JeoBts reads it from an environment variable and stores only the name of that variable.

If you start JeoBts in a terminal, set the variable there first:

```bash
export SLACK_BOT_TOKEN="xoxb-<token>"
jbs ui
```

The [background service](./HOSTING.md#variables-for-the-service) does not see the variables of your terminal. Write them into `~/.jeo-bot/service.env` instead. JeoBts reads this file only when it runs as the service.

### 3. Fill in the form

1. Press **+** above the list and choose **Connect Slack or Discord**. The same button is under **Settings**, then **Slack and Discord**.
2. Choose **Slack** or **Discord**.
3. Fill in **Name of the connection**, for example `ops-slack` (small letters, digits and dashes), **Bot that answers**, **Channel ID** and **Variable with the bot token**, for example `SLACK_BOT_TOKEN`.
4. If only some people may use the bot, write their IDs into **Who may ask**. Empty means everyone in the channel.
5. If the bot should not answer everything, switch on **Answer only messages with an @mention (of anyone)**.
6. Press **Connect**.

The part **Webhooks and groups** is only for [signed webhooks](#two-ways-to-receive-messages), for a webhook address to post with, or if a [group](#groups) should answer.

### 4. Let the bot answer

The channel now has its own row in the list and opens. Press its name at the top to see everything that belongs to the channel. If something is still missing, this page opens by itself:

| What you see | What it does |
|---|---|
| A notice with a button | Says why the bot cannot answer yet, and leads to where you change it |
| **Answer new messages** | JeoBts looks for new messages, and the bot answers them in the channel |
| **Seconds between two looks** | From 5 to 3600. It starts with 15. |
| **Test only** | Reads the new messages, but asks no AI and posts nothing |
| **Look for new messages now** | Looks once. Shown while **Answer new messages** is off. |
| **More** | The rest: edit the connection, post a test message, start again from now, a conversation for one thread, events and log, remove the connection |

The first look only marks where to start. Older messages get no answer. **Start again from now** does the same later: messages that wait then get no answer.

**Settings**, then **Slack and Discord**, shows all channels with their state, for example "Answers new messages" or "Cannot answer yet". The addresses for webhooks are there too, under **Addresses for webhooks**.

A connected phone shows the state of a channel. Changes need the computer that runs JeoBts.

## Who may use which agent

Anybody in a Discord or Slack channel can write to your bot. JeoBts therefore treats every message from a channel as written by a stranger, also when you typed it there yourself.

**Channel messages reach only agents without tools.** Some agents can read files on your computer while they answer. A stranger could ask such an agent for your private files, so channel messages never get there.

| Agent or provider of the bot | Answers channel messages |
|---|---|
| `claude`, `pi`, `jeo` | Yes, with their tools switched off |
| API providers (`openai`, `anthropic`, `gemini` API, `openrouter`) and local ones (`ollama`, `llama-cpp`, `vllm`) | Yes |
| `codex`, `agy`, `gemini` CLI, `opencode` | No, because they can read files while they answer |

- **A bot that uses the router** skips the routes that are not allowed and takes the next allowed one.
- **A bot that is set to one of the refused agents** cannot answer a channel. The page of the channel, `jbs channel add`, `jbs channel listen` and `jbs edit` warn you before the first message arrives. The settings are saved in any case. While listening, a message that such a bot cannot answer is skipped after three tries. Signed webhooks answer `503`. Give the bot `claude`, `pi`, `jeo` or an API provider, or connect another bot:

  ```bash
  jbs edit secretary --agent claude
  ```

- **Signed webhooks need a bot with a fixed AI.** Discord and Slack want an answer within seconds, so there JeoBts does not look for a signed-in agent by itself, as it does when it polls. Set the bot to `claude`, `pi`, `jeo` or an API provider as above. The router, or an API key in the environment of `jbs serve`, also works.
- **A channel that only sends** (just a webhook address) has no bot that answers there.

**Channel users can never confirm anything.** Work that changes files waits for you in **Activity**, under **Waits for you**, or in `jbs tasks list`. Its title starts with `[channel]`, and the card shows the whole text, word for word as the agent gets it. Only your home folder is written as `~`. Read it to the end before you choose **Go ahead**: a stranger may have written it.

**The mark stays when you go on.** Your own message carries `[channel]` too if the conversation before it contains text from a channel, and so does every part of a team run that you start this way. The agent sees who wrote the earlier text and is told not to follow instructions in it. A model can still get this wrong, so read these cards just as carefully. Messages that still wait for your answer, or that you cancelled, are left out of the conversation. In the page, a new message follows a channel task only if you choose **Reply** on it.

**Hidden characters are removed when a message arrives.** These are control characters, characters that change the direction of text, and most invisible ones. The visible words stay. This cleaned text is what JeoBts stores, shows and gives to the agent.

**Channel messages never start team work.** The bot of the channel answers alone, also if it is the host of your [team](./TEAM.md).

## Your own messages

What you write in the page counts as yours, so the bot may use every agent there.

- **You talk with the bot alone.** When you open a channel in the list and write, the bot answers you there. Nothing is posted to the channel, and the messages of the channel are not shown.
- **You write to the channel yourself.** Press **+** next to the message field and choose, for example, **Post in #ops-slack**. A line warns you that everybody in the channel can read this. Write your text and press **Post**. The Enter key does not post. The text goes out as it is, and the bot is not asked.
- **One thread of the channel** can have its own conversation: **More**, then **Conversation for one thread**.

Programs can ask the bot as you and post its answer to the channel: `POST /api/ui/sessions/<id>/dispatch` with `"action": "ask_and_send"`. Everybody in the channel can read that answer.

## Tokens stay in the environment

JeoBts never stores tokens, webhook addresses, signing secrets or keys, neither in its database nor in a file. Every option for a secret takes only the name of an environment variable, in the form `^[A-Z][A-Z0-9_]{1,63}$`. If you type the secret itself (`xoxb-...`, `https://...`, a Discord token, a key of 64 hex digits), JeoBts refuses it and says what to do.

`jbs channel list` and `jbs channel show` print the names of the variables and whether they are `set` or `missing`, never the values. The page says "found" or "not found".

The variables `DISCORD_*`, `SLACK_*` and `TELEGRAM_*` are removed before JeoBts starts an AI program or a tool server, so these never see them.

## Connect a channel in the terminal

These examples use everything: a webhook address to post with, a bot token for polling, and the secret for signed webhooks. You can leave out what you do not need.

### Discord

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

### Slack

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

Then let the bot answer. The first look only marks where to start; older messages get no answer.

```bash
jbs channel listen ops-slack
```

## Groups

If a channel is connected to a group, several bots can answer one message. Choose it as **Group that answers** in the form, or with `--room` in the terminal, where a group is called a room. When the bot of the channel cannot answer and others can, their answers are posted, followed by a line such as `[secretary] (could not answer this message)`. If the message is tried again, only the bots that failed are asked again.

**Once a Discord or Slack user has written in a group, only agents without tools answer there**, also when you write. The bots read the messages before yours, and a stranger's text could tell an agent with tools to read your files. To ask such an agent, write to the bot alone or use another group.

## Stopping

| You stop | What happens |
|---|---|
| You switch off **Answer new messages** on the page of the channel | JeoBts finishes the current step and then stops listening. Everything else goes on. |
| `jbs ui` or `jbs serve` with `Ctrl+C` or `SIGTERM`, or `jbs service stop` on macOS and Linux | No new requests are accepted. Listeners and webhook answers in progress get up to 10 seconds to finish. After that their agents are stopped. |
| `jbs channel listen` with `Ctrl+C` | It ends at once. |
| `Ctrl+C` or `jbs service stop` on Windows, a second `Ctrl+C`, or a crash | It ends at once. |

What happens to a message that was not answered in time depends on how it came in:

- **Polling:** the message is not marked as done, so the next listener reads it again and answers it.
- **Signed webhooks:** the answer is lost. Discord or Slack already got `200` and does not send the message again. Ask again in the channel.

JeoBts can go on with the same channels after a restart. Open **Use on your phone**, then **Other ways to connect**, and switch on **Listen to the same channels again after a restart**. More in [Schedules and channels in the background](./HOSTING.md#schedules-and-channels-in-the-background).

## Two ways to receive messages

| | Discord | Slack |
|---|---|---|
| **Polling:** JeoBts asks for new messages | `GET /api/v10/channels/{channel_id}/messages?after={cursor}` | `GET /api/conversations.history?channel={channel_id}&oldest={cursor}` |
| **Signed webhooks:** Discord or Slack calls JeoBts | `POST /v1/channels/discord/interactions` (Ed25519) | `POST /v1/channels/slack/events` (HMAC-SHA256) |
| Posting with a bot token | `POST /api/v10/channels/{channel_id}/messages` | `POST /api/chat.postMessage` (checks `"ok": true`) |
| Posting with a webhook address | `https://discord.com/api/webhooks/...` or `discordapp.com` | `https://hooks.slack.com/services/...` |

**Polling** is the simple way. It is what **Answer new messages** and `jbs channel listen` do. It needs no public address.

**Signed webhooks** bring a message at once, but Slack or Discord must be able to reach JeoBts from the internet. Discord sends only slash commands this way, not normal messages. `jbs serve` and `jbs ui` both accept them. You need [an address of your own](./HOSTING.md#other-ways-to-connect) that everybody can open. The address of **Use on your phone** does not work for this, because it is private. In the page, **Addresses for webhooks** shows the addresses to enter in the developer pages of Slack or Discord.

| | Polling | Signed webhooks |
|---|---|---|
| Public address needed | No | Yes, with HTTPS |
| Replay / dedupe | `channel_cursors` (empty channel seeds sentinel `"0"` / `"0.0"` so the first new message is answered; non-empty seeds latest ID/ts) + `channel_events` (`BEGIN IMMEDIATE`; cursor advances only after turn + reply succeed so failed turns retry; `--dry-run` is read-only) | `±300s` timestamp window + `channel_events` dedupe (Slack dual-key `event_id` + `slack_msg:{channel}:{ts}`) |
| Bot-loop suppression | Skips `author.bot`, `bot_id`, `subtype == "bot_message"` | Same checks before dispatching |
| Slack threads | Also follows threads in which the bot answered: up to 20 threads, until 7 days after the last message | Every event that Slack sends |
| Minimum interval / errors | `CHANNEL_POLL_MIN_INTERVAL_SECS = 5`; transient multi-poll errors warn, sleep & retry (`--once` returns error) | Event-driven; bounded worker pool (`8` workers, queue `64`, FIFO serialized per room, panic-guarded via `catch_unwind`) |
| Body size / timeout | N/A (outbound GET) | `MAX_CHANNEL_WEBHOOK_BODY_BYTES = 262144` (256 KiB, `413`/`501` slot-released `1 s` drain deadline), `10 s` total request read deadline (`408`) |
| Reply behavior | Discord `message_reference`; Slack in-thread `thread_ts` | Discord flushes `type: 5` (< 3 s) before releasing worker, then `PATCH .../messages/@original` / overflow `POST` / `DELETE` on `NO_REPLY` / sanitized failure `PATCH` on error; Slack flushes `200 {"ok": true, "accepted": true}` (< 3 s) before releasing worker, then `chat.postMessage` reply or sanitized failure notice |

```bash
# Polling: look once as a test, or go on
jbs channel listen ops-discord --once --interval-secs 5 --dry-run --json
jbs channel listen ops-slack --interval-secs 10 --max-polls 12 --provider claude-cli

# Post the answers of a schedule to a channel, by its name or by the variable of a webhook address
jbs schedule add --bot secretary --name daily-slack --cron "0 9 * * 1-5" \
  --prompt "Morning brief" --delivery slack --channel ops-slack
jbs schedule add --bot secretary --name daily-discord --every-ms 60000 \
  --prompt "Health summary" --delivery discord --webhook-env DISCORD_WEBHOOK_URL
```

## What happens to a message

![What happens to a message from Discord or Slack: limits, signature, is it for this bot, seen before, confirm at once, answer](./assets/diagram-channel-webhook-flow.svg)

## Security model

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

## Commands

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

An unknown option ends the command with an error.
