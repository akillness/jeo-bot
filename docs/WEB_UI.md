# `JeoBts` Web UI Guide

[English](./WEB_UI.md) · [한국어](./WEB_UI.ko.md)

`jbs ui` opens JeoBts as a page in your browser. Everything happens on one screen: your chats on the left, the conversation beside them. Everything else opens in a window on top and closes again.

The page is part of the program. It loads nothing from other websites, and only this computer can open it until you [connect your phone](#use-on-your-phone).

> **New in `0.0.5`**: one screen for everything, **Use on your phone** with a QR code, and short explanations behind a small **i**. If you know `0.0.4`, see [Where is ... now?](#where-is--now)

## Start and Sign In

```bash
jbs ui
```

1. Open the address that the terminal shows, normally `http://127.0.0.1:4789`.
2. Copy the token from the terminal into the field on the page and press the button below it.

This browser then stays signed in for 24 hours, or until you stop JeoBts. `Ctrl+C` in the terminal stops it. It first finishes what it is doing, for up to 20 seconds. A second `Ctrl+C` ends it at once. On Windows, the first one already does.

If you do not want a new token at every start, use the file that JeoBts makes for this:

```bash
jbs ui --token-file ~/.jeo-bot/daemon.token
```

To keep JeoBts running in the background, see [HOSTING.md](./HOSTING.md).

### Options of `jbs ui`

```bash
jbs ui [--bot <slug>] [--host 127.0.0.1] [--port 4789] [--token-env <VAR> | --token-file <path>]
  [--public-origin https://<host>] [--dry-run] [--no-executor] [--allow-non-loopback] [--rate-limit <n>]
```

| Option | What it does |
|---|---|
| `--port <n>` | Another port than 4789 |
| `--token-file <path>` | Reads the token from a file that only you can read (`chmod 600`). `~/.jeo-bot/daemon.token` is made if it is missing. |
| `--token-env <VAR>` | Reads the token from an environment variable. Use this or `--token-file`, not both. |
| `--dry-run` | Test mode: no AI is asked and nothing changes. |
| `--no-executor` | The page only watches. Nothing starts here. |
| `--public-origin https://<host>` | A fixed address of your own tunnel. See [HOSTING.md](./HOSTING.md). |
| `--bot <slug>` | The bot for [API](#rest-api) requests that name no bot. A slug that does not exist ends the start. |
| `--rate-limit <n>` | Requests per minute, 120 at first |
| `--host`, `--allow-non-loopback` | Opens the port to your network. See the warning below. |

A token of your own needs at least 16 characters, and 32 with `--allow-non-loopback`.

**Do not use `--allow-non-loopback` to reach JeoBts from your phone.** The token and your messages then travel without encryption. [Use on your phone](#use-on-your-phone) is easier and private.

`jbs serve --ui` shows the same page at `http://127.0.0.1:7878`, next to the interface for other apps. It starts no work of its own.

## The Screen

![Writing to the bot Tok in JeoBts: the answer appears, then the + menu opens and an info bubble explains one option](./assets/ui-chat.gif)

*A stand-in program wrote the answers in the recordings of this guide, not a real AI model. Nothing was sent to Slack or Discord.*

### The List

The list **Chats** has one row for each bot, each group and each channel in Slack or Discord.

- A press on a row opens it.
- The second line shows the newest message, or what the bot does now.
- A number means that a bot waits for your answer. A dot means that there is a new answer.
- Chats with a question for you come first, then the newest ones.
- The bot that leads your [team](./TEAM.md) has the label **Leads the team**.

**+** next to **Chats** adds something: **New group**, **Add a bot** or **Connect Slack or Discord**.

The field **Search bots and messages** looks through the names and the newest messages. While you search, you can choose **All**, **Bots**, **Groups**, **Channels** or **Archived**.

Below the list are **Activity**, **Use on your phone** and **Settings**.

![The chat list: an unread answer, a search for "picnic", the filter for groups, and the earlier conversations of a bot](./assets/ui-list.gif)

### The Conversation

The head shows who you talk to and what the bot does now. A press on the name opens [About](#about-a-bot-a-group-or-a-channel). In a chat with a bot, the pencil starts a [new conversation](#start-a-new-conversation).

Your messages are on the right, the answers on the left. While a bot works, you see **Working** and the button **Stop**.

If the host shares your request with the team, each part has its own row with the bot and its state. Afterwards you get one answer. The line below it, for example "3 bots helped", opens [How it was done](#details-and-how-it-was-done).

The button **...** at a message opens a small menu:

| Entry | What it does |
|---|---|
| **Reply** | Your next message follows this answer. The team does not help then. |
| **Copy text** | Copies the message |
| **Details** | Shows how the answer came about, or what went wrong |
| **How it was done** | At an answer of the team, instead of Reply and Details |

**Older messages** at the top loads what came before.

If the connection breaks, a line under the head says so. The page connects again by itself. **Try now** does it at once.

### The Message Field

Write into the field at the bottom. `Enter` sends, `Shift+Enter` starts a new line. On a phone, `Enter` starts a new line and the arrow sends. What you have typed stays in its chat when you open another one.

**+** beside the field opens [options for your messages](#the--menu).

In a group, only the bots that you call with `@` answer. The names of the bots are above the field, so one press is enough. In a channel, you talk with your bot alone: nothing goes to Slack or Discord until you choose **Post in #...**. What other people write there does not appear here.

### The First Steps

As long as something is missing, an empty conversation shows **Get started**:

1. **Connect an AI**. Your bots need one to answer.
2. **Add the starter bots**. Press **Choose bots**. All of them are ticked at first. Untick the ones you do not want and press **Add the chosen bots**. The page **Team** opens. Turn on **Use the team** and press **Save**. If the bots are there but the team is still off, this step is called **Switch on the team**.
3. **Talk to Jeo**. Write what you need.

The steps go away when all three are done, or when you press **Hide these steps**.

## Start a New Conversation

Open the chat with a bot and press the pencil at the top right. The screen is empty, and the bot no longer looks at what you said before. Nothing is stored until you send the first message. Its first line becomes the name of the conversation.

To go back to an older conversation, press the name of the bot at the top. **Earlier conversations** lists the newest ones, and **Show all** the rest. There you can also rename, pause, archive or delete the open conversation. A paused or archived one says so above the message field, with a button to go on.

If you never press the pencil, everything goes into the **First conversation** of the bot.

## The + Menu

Everything here has a normal setting. What you change appears above the field as a small label, and **x** takes it away again. You only see what works in the open chat. In a group, for example, that is **Test only** and **Call a bot**.

**For this conversation**

| Option | What it does |
|---|---|
| **Change files in a project** | The bot may change files in the folder below. It always asks you before it starts. The send button says **Start**. If the bot may only read, **Set it up** opens the right setting. |
| **Folder** | The folder of your project, as a whole path, for example `/Users/me/projects/my-app`. A paired phone can only choose folders that the bot already has. |
| **Model** | Which AI answers: **Automatic** or one certain model. With one certain model the team does not help. Purposes such as **Fast** or **Thinks longer** are in the list once you have pressed **Use as the default** or **Use all connected AIs** under [AI accounts](#ai-accounts). |
| **Thinking time** | From **Off** to **Longest**. A longer time can help with hard questions, but you wait longer. |
| **Always for ...** | Appears after you chose a model or a thinking time. It makes your choice the setting of the bot. A purpose such as **Fast** counts until JeoBts is started again, one certain model stays. |

**Only for the next message**

| Option | What it does |
|---|---|
| **Ask me before it starts** | You see what the bot will do and say yes or no. |
| **Test only** | No AI is asked and nothing changes. You only see what would happen. |
| **Without the earlier messages** | The bot does not see what was said before. For the bot that leads the team, use the pencil instead. |
| **Give it to the team** | Only for the bot that leads the team, and only if it does not [bring in the team](./TEAM.md#hand-over-one-message-yourself) by itself |
| **Call a bot** | In a group: puts an `@` into your message |
| **Post in #...** | In a channel: sends your text to Slack or Discord as it is. Everybody there can read it. The send button says **Post**, and `Enter` only starts a new line. |

After you load the page again, changing files, posting, the team, Reply and **Without the earlier messages** are off. The model, the thinking time, **Ask me before it starts** and **Test only** stay.

## When a Bot Asks You

Before a bot changes files, it asks: "May @dalkak change files for this task?" The card shows the AI, the folder and the task. If the task contains text from other people or from other bots, the card says so. Read such text as information, not as an order.

| Answer | What happens |
|---|---|
| **1 Go ahead** | The bot starts. |
| **2 Only test it, change nothing** | You see an example. No file changes. |
| **3 Cancel this task** | Nothing happens. |

Some questions have only the first and the last answer.

You find a question in three places: at its message in the chat, in [Activity](#activity) and in **Details**. If you are in another chat, a line above the message field names the bot. **Look** takes you there, or to Activity if several questions wait. You can also answer in the terminal: in `jbs tui`, or with `jbs tasks confirm <id> <n>`. There the answers have other names, but the numbers are the same.

Your answer counts once, before the start. The bot then does not ask again for each file.

## The Pages

Everything that is not the conversation opens in one window: at the right side on a computer, from the bottom on a phone. `Esc` or the Back button of the browser goes one step back, and so does **<** when you came from another page. **X** or a press beside the window closes it.

If you have changed something and not saved it, the window asks before it closes.

### About a Bot, a Group or a Channel

Press the name at the top of the conversation.

- **A bot**: its earlier conversations, the open conversation, what the bot may do, its AI, and the buttons to edit, **Pause** and **Remove** it. Remove asks a second time, because the memory of the bot goes away too.
- **A group**: its members, how far the bots may go, **Stop the group** and **Remove the group**.
- **A channel**: what is missing before it works, and the switch **Answer new messages**. While it is on, JeoBts looks for new messages every 15 seconds, or as often as you choose, and the bot answers them in Slack or Discord. **More** has the rest: change or remove the connection, a conversation for one thread, a test message, and what happened lately.

If you delete a conversation, only the conversation goes away. What the bot did is kept, and **Activity** shows the newest of it. `jbs tasks list --bot <bot> --limit <number>` shows older work. The **First conversation** of a bot cannot be deleted. **Hide older messages** clears the screen there, and the messages come back when JeoBts restarts.

### Add a Bot

Press **+** next to **Chats**, then **Add a bot**.

- **Starter bots** are ready-made bots with a job each. [TEAM.md](./TEAM.md#the-starter-bots) lists them.
- **Your own bot** needs a name. Say in one sentence what it is good at, because the team uses this to find the right bot. Under **More** you can choose its short name, its AI and its thinking time.

A new bot only reads, unless you choose that it may change files. Full access can only be given in the terminal.

### Edit a Bot

Press the name of the bot, then the button with its name, for example **Edit Dalkak**.

| Field | Meaning |
|---|---|
| Name, What it does | The list shows them. The team also uses the description to find the right bot. |
| Picture | One of eight pictures, or the initials |
| Personality and rules (SOUL.md) | These words go into every request to this bot. If the text contains something that looks like a password or key, you can only change it in the file. |
| Model | **Automatic** or one certain model. It counts from the next task on. |
| Access | Read-only, or may change files in its project folder. JeoBts still asks you once before each task that may change files. |
| Project folder for code | The folder in which the bot changes files, for example `~/projects/my-app`. If it is empty, the bot uses its working folder. |
| Working folder | The bot starts here when it chats. Some AI programs can read the files in it. |
| May use connected tools (MCP) while read-only | These tools can change things in other apps, even while the bot is read-only. |
| Tools, Skills | Default, only the ones you choose, or none |
| Extra skill folders | You can only stop using them here. |

The folder must exist. Your home folder itself, hidden folders, `~/Library`, system folders and the folder of JeoBts are refused, also when a link leads there.

Some things only work in the terminal, for example full access:

```bash
jbs edit helper --access full
```

Be careful with it: a coding bot with full access does not ask before it changes files in its own coding folder when you give it work in the terminal. In the browser, in the team, in channels and in scheduled jobs it still asks.

The picture and the personality can be set there too:

```bash
jbs edit helper --avatar memo --soul-file ./SOUL.md
jbs edit helper --clear avatar
```

### New Group

In a group, several bots talk with you and with each other. Press **+** next to **Chats**, then **New group**. Give it a name, choose the members and press **Make the group**.

Only a bot that you call with `@` answers. Bots can call each other too. Under **Limits** you choose how far they may go before they stop and wait for you: 4 passes from bot to bot and 12 answers to one message at first.

If two members have the same name, that name may call neither of them. The page then says so and shows what to write instead, for example `@bot-2`.

### Connect Slack or Discord

Press **+** next to **Chats**, then **Connect Slack or Discord**. Enter a name, the bot that answers, the channel ID and the name of the environment variable that holds the bot token.

**Never type the token itself.** JeoBts only stores the name of the variable.

If only some people may ask the bot, enter their IDs under **Who may ask**. Empty means everyone in the channel.

The page of the new channel opens afterwards. Turn on **Answer new messages** there. [CHANNELS.md](./CHANNELS.md) explains where to get the token, and which AIs may answer there.

![Adding a Slack channel in Settings: name, channel ID and the name of the token variable. The channel stays "Not connected" until the variable is set](./assets/ui-channels.gif)

### Activity

Everything you asked a bot to do.

- **Waits for you** is at the top: questions, plans of the team and skills to approve. Answer them right here.
- Below, a search and the list **Show** help you to find older work: **All**, **Working**, **Waiting in line**, **Done**, **Failed**, **Stopped**, only the open bot, or **Team work**.
- **Stop** ends work that is still going on.

![The page Activity: a bot asks before it changes files, gets a yes, and finishes the task](./assets/ui-tasks.gif)

### Details, and How It Was Done

A press on an entry in Activity opens **Details**: the answer or what went wrong, what you asked, which AI did it and how long it took, and every step.

For work of the team, **How it was done** shows the plan, each part with its bot, and the result. **Why these bots?** opens the reasons. While it is still going on, **Cancel team work** ends it. [TEAM.md](./TEAM.md#why-was-this-bot-picked) explains this page.

### Use on Your Phone

This is the easiest way to JeoBts from your phone. You need the free app Tailscale on this computer and on the phone, signed in with the same account. It connects only your own devices. Your bots and files stay on this computer.

1. Press **Use on your phone** below the list.
2. Press **Connect my phone**. The page tells you if something is missing, and what to do.
3. Point the camera of the phone at the code. JeoBts opens there and is signed in. An iPhone or iPad asks first: **Put it on the home screen** or **Just open it here**. [HOSTING.md](./HOSTING.md#iphone-and-ipad) explains the difference.

A code connects one device and is valid for 5 minutes. A new one then appears by itself. After a few codes you press **New code**.

![Connecting a phone: one button makes a QR code, and after the scan the phone appears in the list of devices](./assets/ui-phone.gif)

Before you press the button, the page says that the name of this computer goes into a public list. That is so for every secure web address, and it cannot be taken back. Nobody can open JeoBts with the name alone. If the name tells too much, rename the computer in Tailscale first.

Later the same page shows **Your devices**. **Remove** asks a second time and then signs the device out at once. **Switch phone access off** closes the address for all of them.

**Other ways to connect** has the rest: the address of another tunnel, a pairing code to type, how many days a device stays signed in, and whether scheduled jobs run. [HOSTING.md](./HOSTING.md) explains all of it. In the terminal, `jbs mobile` does the same as the button.

### Settings

**Settings** lists the pages below. Each row also says how things are, for example "OpenAI Codex is connected". The last row, **Sign out**, signs this browser out.

#### AI Accounts

One row for each AI, the connected ones first. Press a row to open it.

- For an AI with a sign-in of its own, such as Codex or Claude Code, the row shows the command for the terminal. Run it, come back and press **Look again**. OpenAI Codex signs in with ChatGPT, Claude Code with Claude, and Antigravity with Google.
- For an AI with a key, choose where the key is: saved in JeoBts, or in an environment variable. Press **Save**. A saved key stays on this computer and is never shown again. **Test** asks the AI once.
- An AI on this computer, such as Ollama, needs no key. Check its address and press **Save**.

**Use as the default** makes an AI the first choice for all bots that are set to **Automatic**. The others help when it cannot answer. **Use for ...** gives it to the open bot only. **Use all connected AIs** lets JeoBts choose the one that suits the message. Then none of them says **Default**, unless there is only one or `jbs setup` has set a fixed order. A new AI does not take over: the one that says **Default** is still asked first. If JeoBts chooses, the new one is one more to choose from. **Remove** asks a second time and says who used that AI.

#### Team Page

Here you turn the team on, choose the bot that leads it, and see its members. **Try it** shows who would take a request, without starting anything. Changes count only after you press **Save**. [TEAM.md](./TEAM.md) explains every setting.

#### Slack and Discord

One row for each channel. A press opens [About](#about-a-bot-a-group-or-a-channel). The switch below them lets JeoBts listen to the same channels again after a restart. **Addresses for webhooks** are only needed if Slack or Discord should send messages to JeoBts by themselves.

#### Look and Language

- **Colours**: Light, Dark or Auto
- **Layout**: Roomy or Compact
- **Language**: English or Korean. At first the page follows your browser.
- **Keys**: the list of [keys](#keys)

#### Status

Shows whether the page is connected, how many tasks run right now, and how many bots, groups and channels there are. **Load again** fetches everything anew.

#### For Experts

JeoBts works well without these four pages. On the first three you choose at the top which **Bot** you look at.

**Skills**: ways of working that a bot suggests to keep. Press **Read the text of this skill** to see all of it. None is used before you tick **I have looked at it myself** and press **Approve**. If its files changed after the bot suggested it, the page says so, and you cannot approve it. Skills that were set aside can be restored.

![The page Skills: a bot suggests a way of working, and it is used only after the owner approves it](./assets/ui-skills.gif)

**Memory**: how many things a bot has noted, how many links there are between them, and whether something looks odd. Below **Saved states**, **Go back to this** returns to an earlier state, after you confirm it a second time. The size of the memory is under **Technical details**.

![The page Memory: how much a bot has noted, and saved states that you can go back to after a confirmation](./assets/ui-ontology.gif)

**Screen control**: the rules for bots that want to use a browser or the screen. It is off, and this version has nothing to click or type with, so nothing happens on your screen. Requests that were tested with `jbs evolve cua-eval` and refused stand under **Stopped lately**. The numbers are under **Technical details**.

![The page Screen control: it is off, and every step a bot wanted to take on the screen was refused](./assets/ui-cua.gif)

**JEV**: a small decision service that can run on your computer and give a second opinion. It is off at first.

| Choice | What it does |
|---|---|
| **Off** | JEV is not asked. |
| **Watch** | JEV is asked, but its answer changes nothing. |
| **Assist** | The answer of JEV is taken into account. |
| **Strict** | JEV can stop an action, also when it does not answer. |

This counts for all bots at once. The team has [a switch of its own](./TEAM.md#jev-an-optional-second-opinion).

![The page JEV in Korean and in light colours: choosing whether JEV is off, only watches or helps](./assets/ui-jev-ko-light.gif)

## The Small i

An **i** beside a word explains it. Press it, and a bubble opens. Press it again, press somewhere else or use `Esc`, and it closes. It never opens by itself. Warnings that you must see are never hidden there.

## Keys

The number keys work while you are not writing in a field. On a computer, `Esc` leaves the message field.

| Key | What it does |
|---|---|
| `1` | The list of chats |
| `2` | Slack and Discord |
| `3` | Back to the conversation |
| `4` | Activity |
| `5` | AI accounts |
| `6` | Skills |
| `7` | Memory |
| `8` | Screen control |
| `9` | Team |
| `0` | Use on your phone |
| `Esc` | One step back |
| `Enter` | Send. On a phone: new line |
| `Shift` + `Enter` | New line |

In the list, the arrow keys move up and down and `Enter` opens a chat. The number keys do nothing together with `Ctrl`, `Alt`, `Cmd` or `Shift`, or while the open page has changes that are not saved.

## On a Paired Phone

You see the same chats as on the computer. **<** at the top left opens the list. The pages come up from the bottom, and the Back gesture closes them one by one.

<p align="center">
  <img src="./assets/ui-mobile-ko.gif" alt="JeoBts on a phone in Korean: a conversation opens, Jeo answers a question about dinner, and the options for a message open" width="320" />
</p>

From the phone you can write, start and stop work, answer questions, make groups, and pause or archive conversations. Changing files also works, in the folders that the bot already has.

These things need the computer that runs JeoBts:

- adding, changing, pausing or removing a bot
- the settings of the team, the AI accounts and the pages for experts
- connecting or changing a channel, and posting in it
- deleting a conversation, removing a group and connecting other devices

These pages say so at the top: "You can look here. Changes need the computer that runs JeoBts." If skills wait for you, Activity only shows how many there are.

On the phone, **Use on your phone** is called **This phone**. It shows how long the phone stays signed in, how to put JeoBts on the home screen, and **Remove this phone**. **Sign out** in the settings removes the phone too. You then need a new code from the computer.

If the phone cannot reach JeoBts, the page says what to check, for example whether the computer is awake. It connects again by itself.

## What the Page Stores

Your chats are stored on the computer that runs JeoBts, not in the browser. The browser only keeps small things:

| What | Until when |
|---|---|
| That you are signed in (a cookie that scripts cannot read, and a number that protects against foreign websites) | You sign out, or the sign-in ends |
| Colours, layout, language, hidden steps | You clear the data of the website |
| The chat that was open last, and which answers you have seen | You clear the data of the website |
| Text that you have typed but not sent, with its options | You close the tab or sign out |
| The look of the page (texts of the buttons, pictures), so that it opens while the computer is away | The next version replaces it |

Your access token, the keys of your AIs and the answers of the bots are never stored there.

## Where Is ... Now?

For people who know `0.0.4`:

| In `0.0.4` | Now |
|---|---|
| The menu at the left, the bar at the bottom of the phone | The list of chats with three rows below it: Activity, Use on your phone, Settings |
| Bot Sessions: the cards of the sessions | The list. Older conversations: the name at the top, **Earlier conversations** |
| Create Session | The pencil. For a group or a channel: **+** next to **Chats** |
| Bots: + Bot, Edit, Pause, Remove | **+** next to **Chats**, then **Add a bot**. The rest: the name at the top |
| Discord & Slack | **+** next to **Chats** to connect, the name at the top of a channel for its settings |
| Answer new messages (once) | The name of the channel, **Look for new messages now** |
| Chat & Rooms, Room | The screen itself. A room is called a group. |
| Chat / Coding Agent | **+** at the message field, **Change files in a project** |
| Model, Thinking, Require confirm, Dry-run | **+** at the message field. The last two are called **Ask me before it starts** and **Test only**. |
| /new Reset | The pencil. To hide old messages: the name at the top, **Hide older messages** |
| Tasks & Queue, Needs you | **Activity** |
| Inspect | **...** at the message, then **Details** |
| Team | **Settings**, **Team** |
| Starter bots | **+** next to **Chats**, then **Add a bot** |
| Runs, Cancel run | **Activity**, **Show: Team work**, and **Cancel team work** |
| Providers & JEV | **Settings**, **AI accounts** and **JEV** |
| Set Primary, Sync to Router | **Use as the default** and **Use all connected AIs** in **AI accounts** |
| Devices & hosting | **Use on your phone**. The address of another tunnel and the pairing code: **Other ways to connect** |
| Skills HITL, Knowledge & Ontology, Browser & CUA Gate | **Settings**, **For experts**: **Skills**, **Memory**, **Screen control** |
| LIVE, OBSERVER, DRY-RUN | **Settings**, **Status**. The conversation shows a line only when something is not normal. |
| Light, Dark, KO, EN, Framed, Compact | **Settings**, **Look and language** |
| Refresh | **Settings**, **Status**, **Load again** |

The keys `1` to `9` open the same things as before. `0` is new.

## For Developers

The rest of this page is about the server behind the page: how it protects itself, its interface, and how it shares its data with the terminal.

### Security Model

| Layer | Enforcement |
|---|---|
| Connection budgets | Dedicated `MAX_SSE_CONNS = 16` budget, separate from `MAX_CONNS = 32` and `MAX_PROXY_CONNS = 16`, released via RAII drop guard on disconnect, error, or panic. |
| Host, Origin & CSRF | Strict `Host` validation (DNS-rebinding protection), exact loopback `Origin` (`http://127.0.0.1:<port>`, `http://localhost:<port>`, `http://[::1]:<port>`) or the one public `https` origin that you set, `Sec-Fetch-Site` check, and constant-time per-session `X-Jeo-Csrf-Token` header verification on every mutating `POST /api/ui/*` route (except `POST /api/ui/auth` and `POST /api/ui/pair`). External/lookalike/wrong-port `Origin` and missing/mismatched CSRF return HTTP `403`. Mutating routes reject `GET` with HTTP `405`. Zero wildcard `*` CORS. |
| Public address & paired devices | Requests through the public origin reach only the Web UI, `/healthz` and the signed Slack and Discord webhooks; everything else returns `403 public_origin_forbidden`. While no public address is saved, a request that came through a tunnel or proxy gets `403 public_address_not_saved`, except for the signed webhooks. A paired device gets its own `jeo_ui_device` cookie (`HttpOnly; SameSite=Strict`, `Secure` on the public origin); SQLite keeps only the SHA-256 of its secret. Paired devices, and anybody who signs in on the public origin, may only write, start and stop work, answer questions, and make or change conversations and groups ([On a Paired Phone](#on-a-paired-phone)). Every other change returns `403 owner_session_required`, also `channel_name` and `external_thread_id` of a conversation. While **Only my Tailscale account** is on, a visitor with another account gets `403` for every path except the signed webhooks. |
| Auth & session cookie | CSPRNG token (`getrandom`) printed once on startup, or your own token from `--token-env <VAR>` or `--token-file <path>` (compared in constant time). A token that JeoBts made is also in `~/.jeo-bot/ui-<port>.token`, readable only by you, so that `jbs mobile` finds the running JeoBts. `Ctrl+C` removes this file. One that a closed window leaves behind opens nothing, and the next start removes it. Unless you name a token yourself, `jbs mobile` sends one only after `GET /healthz?nonce=<64 hex digits>` at `127.0.0.1` has answered with a `proof` that needs `~/.jeo-bot/daemon.token`. If the file is missing, JeoBts makes it when it starts. A token of your own in it needs at least 32 characters for a proof. A sign-in with the token lasts 24 hours or until `JeoBts` stops. Accepts `Authorization: Bearer <token>` (invalid `Authorization` fails closed without falling back to cookie) or the `jeo_ui_session` cookie (`HttpOnly; SameSite=Strict; Path=/`) issued by `POST /api/ui/auth` so browser `EventSource` authenticates without URL tokens. Query-string `token`, `auth`, `api_key`, `api-key`, `x-api-key`, `apikey`, `access_token`, `authorization`, `bearer`, `jeo_ui_session`, `session`, and `key` are rejected with HTTP `400`. |
| Response headers | Applied to static, UI API, UI error, and SSE responses: `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`. (Malformed transport-level requests rejected before UI routing return minimal JSON errors.) |
| Asset & payload safety | Embedded assets via `include_str!` (no external CDN/fonts/Node build), `textContent`-only DOM updates + `createElementNS` SVG icons (zero `innerHTML`/`outerHTML`/`insertAdjacentHTML`/inline JS/inline styles), ANSI / C1 / invisible & zero-width / BiDi (`is_invisible_or_bidi_char`) / OSC 52 stripping **before** `redact_secrets` (plus `redact_secrets_and_pii` on all self-evolving REST/SSE payloads while preserving exact 64-hex hash fields unless matching the active token), newline-split secret and active UI token redaction across REST and SSE, and rejection of active UI tokens before persisting config/task fields into `bot.json` or `state.db`. |

### REST API

All `/api/ui/*` routes enforce Host/Origin/CSRF checks and authentication (except `POST /api/ui/auth` and `POST /api/ui/pair`, which start a session).

| Endpoint | Purpose |
|---|---|
| `POST /api/ui/auth` | Exchanges the access token for an `HttpOnly; SameSite=Strict; Path=/` `jeo_ui_session` cookie. |
| `POST /api/ui/pair` | Exchanges a pairing code (`{code, label}`) for a `jeo_ui_device` cookie. `open` in the answer is the chat that came with the code, or `null`. `401` for a wrong, used or expired code, `429` after 10 attempts in a minute. |
| `POST /api/ui/logout` | Ends the session and clears its cookie. On a paired device this also removes the device. |
| `GET /api/ui/state` | Current state (bots, defaults, queue summary, runtime flags). Only the owner at this computer also gets `phone_needs_look`: `true` when phone access has a problem. |
| `GET /api/ui/tasks` | Lists tasks with optional `?bot=<slug>&state=<state>&limit=<n>` filters. |
| `GET /api/ui/tasks?conversation=<id>` | The tasks and team runs of one conversation, the newest first. See [below](#messages-of-one-conversation). |
| `GET /api/ui/tasks/<id>` | Fetches task detail and correlated event history. While a task waits for an answer, `confirm_card` holds the facts for the question (kind, bot, agent, model, folder, text from a channel or from other bots), next to the English `confirm_question`. |
| `POST /api/ui/tasks` | Enqueues a new task (`201` with `task`), or starts a team run when the host takes the message to the team (`202` with `run`); honors `MAX_TASK_QUEUE_DEPTH = 64`, dry-run floor, router `--model` rejection, and confirmation risk gate. |
| `POST /api/ui/tasks/<id>/confirm` | Executes an atomic `BEGIN IMMEDIATE` confirmation choice (`choice_index` is 0-based on the REST wire; Web UI buttons, CLI `tasks confirm`, and TUI `/confirm` all display 1-based `[1]`/`[2]`/`[3]` labels). |
| `POST /api/ui/tasks/<id>/cancel` | Cancels a non-terminal task. |
| `GET /api/ui/bots/<slug>` | Everything the bot editor shows, including the personality text. The folders are included only for the owner at this computer. |
| `POST /api/ui/bots/<slug>/config` | Updates name, description, picture, personality, access, folders (`workspace`, `coding_workspace`), tools, skills, model/provider and `ThinkingLevel` (enforces router `--model` rejection and maps `#[serde(alias = "xhigh")]` to `max`). A refused folder answers `400` with `field` and `reason`. |
| `POST /api/ui/bots/<slug>/reset-chat` | Hides the older messages of the first conversation until JeoBts restarts. Nothing is deleted. |
| `GET /api/ui/evolve/overview` | Aggregated self-evolving snapshot (JEV routing trace, bulkhead/circuit-breakers, RTK savings, idle P2 eval, ontology drift & ring-16 snapshots, `kg.db` vs `256 MiB`, `NeedsConfirm`/quarantined skills, CUA gate). Optional `?bot=<slug>`. |
| `POST /api/ui/evolve/jev/mode` | CSRF-protected live JEV mode toggle (`off\|shadow\|advisory\|enforce`) updating `jev.json` and emitting SSE `evolve_update`. |
| `GET /api/ui/orch` | The conversations, channels, groups and the team in one answer (`orch`, `backends`, `sessions`, `channels`, `rooms`, `team`, `ingress_paths`). The bots are in `GET /api/ui/state`. |
| `POST /api/ui/bots` | Creates a bot (`readonly` or `worktree-write`; `full` over HTTP returns `403`). Without a `slug` it is made from the name, and a number is added if that one is taken (`bot`, `bot-2`). A `slug` that you sent and that is taken answers `409`; an answer about the slug has `field` and `reason`. |
| `POST /api/ui/bots/<slug>/pause` · `/remove` | Pauses/resumes or removes a bot (`409` if referenced by channels or sessions). Removing the host turns the team off. Removing a bot that has led team runs deletes those runs, even if another bot is the host now. The page says so before it asks a second time. |
| `GET\|POST /api/ui/sessions` | Lists or creates persistent `bot_sessions` (`direct\|room\|discord\|slack`). |
| `POST /api/ui/sessions/<id>/update` · `/delete` · `/dispatch` | Updates, deletes, or dispatches a prompt (`direct` task, async `room` post, or Discord/Slack `send`/`ask_and_send`/`poll_once`). A paused or archived session returns `409`. Discord/Slack actions from a paired device or the public address return `403`. Deleting a session does not delete its tasks: they keep their `session_id`, stay in `GET /api/ui/tasks`, and appear in no conversation of the page. |
| `GET\|POST /api/ui/channels` | Lists (with env readiness, cursor, audit, live listener state) or adds Discord/Slack channels (env-var names only). `problems` lists the bots that cannot answer there and why; it is empty when all is well. |
| `POST /api/ui/channels/<name>/update` · `/remove` · `/test` · `/send` · `/reset-cursor` | Cursor-preserving in-place update, remove, probe test, outbound send, and cursor reset. |
| `POST /api/ui/channels/<name>/listen/start` · `/listen/stop` | Starts or stops a cancellable background `channel_listen_with_stop` polling thread. |
| `GET\|POST /api/ui/rooms` · `GET /api/ui/rooms/<id>` | Lists, creates, and inspects multi-bot rooms (`room`, `messages`, `handoffs`). The page calls them groups. A room in a list has `last_message` with `sender`, `text` (one line, at most 120 characters) and `created_at`, or `null`. |
| `POST /api/ui/rooms/<id>/post` · `/stop` · `/remove` | Async per-room FIFO post (`202` with `called`, the bots it asks, and `shared`, names that more than one member has, so that they call nobody), stop, which also ends the agents at work, and guarded removal (`409` if bound to a channel). |
| `GET /api/ui/team` | Team settings, members with their state, starter bots, JEV state, report and the newest runs. |
| `POST /api/ui/team/config` | Saves the team. `409` if somebody else saved it in the meantime. |
| `POST /api/ui/team/templates` | Creates starter bots and puts them on the team. |
| `POST /api/ui/team/route-preview` | Shows who would take a request. Nothing runs. |
| `POST /api/ui/team/run` | Starts a team run (`202`). |
| `GET /api/ui/team/runs/<id>` · `POST .../approve` · `POST .../cancel` | Reads, approves or cancels a run. |
| `POST /api/ui/team/runs/<id>/items/<n>/resolve` · `/worker` | Answers a question about a part, or records which bot would have been right. |
| `GET /api/ui/hosting` | Public address, devices and service state. A paired device sees only itself in the list. |
| `POST /api/ui/hosting/config` · `/pair-code` | Saves the hosting settings, or creates a pairing code (`code`, `url`, `qr`, `expires_at`). With `{"open": {"key": "bot:jeo"}}` the new device opens that chat first. Only on the computer that runs `JeoBts`. A refused setting answers `400` with a `reason`. `409` with `phone_entry_left`: another address is saved and phone access is off, but Tailscale kept the entry of `JeoBts`; `message` and `command` say how to remove it. |
| `GET /api/ui/hosting/phone` | Phone access through Tailscale: `state` (for example `ready`, `on`, `not_installed`), the address, and what the owner has to do next. Only for the owner at this computer. |
| `POST /api/ui/hosting/phone/start` · `/stop` | Switches phone access on or off. Starting needs the name that the `GET` returned, for example `{"name": "my-mac.example.ts.net"}`. It answers `202`; ask with `GET` until the state changes. `replace` is needed when another address is saved. |
| `POST /api/ui/hosting/devices/<id>/revoke` | Removes a device. A paired device can only remove itself. |
| `GET /api/ui/evolve/jev` | JEV routing decisions, bulkhead/breaker state, `Receipt v2` audit entries, RTK compression summary, and idle-only P2 eval counters. |
| `GET /api/ui/evolve/ontology` | Ontology type/predicate/entity/edge counts, drift ratio, `drift_halted` status, invariant violations, `kg.db` size vs `256 MiB`, and ring-16 snapshots. |
| `GET /api/ui/evolve/skills` | Pending `NeedsConfirm` promotion/retirement cards (`content_sha256`, lint findings, eval metrics, grace days) and `.quarantine/` entries. |
| `GET /api/ui/evolve/cua` | Gated CUA opt-in state (`enabled = false` default), `Receipt v2` coverage (`null` when `evaluated_count = 0`), recent receipts, and denial log. Optional `?bot=<slug>&limit=<n>`. |
| `POST /api/ui/evolve/ontology/rollback` | CSRF-protected atomic ontology snapshot rollback (`{bot?, version}` with `version > 0`; `GET` returns `405`). Emits SSE `evolve_update`. |
| `GET /api/ui/evolve/skills/text?bot=&skill=` | All files of one skill for the owner (`files` with `name`, `is_text`, `hidden`, `masked`, `text`) and `on_disk_sha256`, the fingerprint of these files. Secrets are masked, and `masked` says in which files; `hidden` marks a file with characters that nobody sees; above 256 KiB only `too_long: true`; a paired device gets `403 owner_session_required`. |
| `POST /api/ui/evolve/skills/decision` | CSRF-protected HITL skill decision (`approve\|reject\|defer`). Requires `owner_confirmed: true` and matching `expected_content_sha256`; routed through `jeo-bot-policy::skill_lifecycle_fsm` and `jeo-bot-kg`. Emits SSE `evolve_update`. |
| `POST /api/ui/evolve/skills/restore` | CSRF-protected `.quarantine/` restore requiring `owner_confirmed: true` and matching `expected_content_sha256`. Emits SSE `evolve_update`. |
| `GET /api/ui/agents` | Sanitized `LoginRouterSnapshot` (`?refresh=1` optional) listing `agy`, `claude`, `codex`, `jeo` (+ extensible adapters), `Discovered` vs `Catalog` vs locked models, masked Orca account summaries (raw emails omitted), `orca_selection_applies_to_direct_cli: false`, safe CLI `login_hint` commands, and ready router profiles. |
| `GET /api/ui/providers` | Unified OAuth + API/local provider status (`?refresh=1` optional), returning `oauth_providers`, `api_providers` (`has_stored_key`, `auth_source`, `api_key_env`, `default_model`, `base_url`, `supports_api_key`, `supports_keyless_local`, zero raw keys), ready counts, and `router` summary. |
| `POST /api/ui/providers/configure` | CSRF-protected API/local provider configuration (`provider`, `model`, `auth_source`, optional `api_key` saved to `0600` `credentials.json` OR `api_key_env`, optional SSRF-validated `base_url`, `sync_router`). Supports `local` (keyless), `stored_key`, and `env_var` for `llama-cpp` and `vllm`. Never echoes `api_key`. |
| `POST /api/ui/providers/test` | CSRF-protected live probe/connectivity test for an API/local provider (`provider`, optional `timeout_ms`). Never echoes `api_key`. |
| `POST /api/ui/providers/remove` | CSRF-protected removal of an API/local provider entry from `credentials.json` (and optional route removal when `sync_router: true`). |
| `POST /api/ui/providers/select` | CSRF-protected selection of any ready OAuth or API/local provider + model for a specific `bot` or as the primary router route (`sync_router: true`). Preserves custom model IDs. |
| `GET /api/ui/accounts` · `POST /api/ui/accounts/select` | Lists the CLI accounts that `JeoBts` manages, or chooses the one to use. |
| `POST /api/ui/agents/refresh` | CSRF-protected re-probe of installed CLI agents, official login statuses, and discovered models. Never spawns interactive TTY logins. |
| `POST /api/ui/agents/select` | CSRF-protected selection of an Orca account and/or default model/role (`chat\|coding\|both`) in `router.json` with strict policy validation. With `"default": true` this agent is asked first. |
| `POST /api/ui/agents/sync-router` | CSRF-protected non-destructive sync of logged-in CLI agents and models into `router.json` (`default` and `coding` profiles). With `"forget_default": true` no AI is asked before the others any more. |
| `POST /api/ui/code` | CSRF-protected Coding Agent runner (`bot`, `prompt`, optional `agent`, `model`, `workspace`, `thinking`, `dry_run`, `parent_task_id`). Enforces `validate_coding_workspace_path`, `ToolGate`, and `Receipt v2`; always ignores client-supplied `confirm_owner` and requires HITL confirmation (`NeedsConfirm` `[1]`/`[2]`/`[3]`) on **every** HTTP-origin non-dry-run coding run (even on `full` bots; setting `role=coding` on `full` bots over HTTP is forbidden with `403`). Raw host workspace paths are redacted in REST/SSE responses and `bot_audit_events`. |

#### Messages of One Conversation

`GET /api/ui/tasks?conversation=<id>&before=<next>&limit=<n>` reads one conversation. `<id>` is the id of a session (`sess-...`), or `bot:<slug>` for the first conversation of a bot. `limit` goes up to 200 and is 50 if it is missing. A paired device may read this too.

```json
{ "tasks": [], "runs": [], "more": false, "counts": {} }
```

- `tasks` and `runs` (the work of the team) come together, the newest first. The parts of a run are not listed again under `tasks`.
- If `more` is `true`, send the value of `next` as `before` to get older ones.
- A run has its whole request, answer and error. Texts of its parts longer than 2,000 characters are cut, and the run has `"cut": true`. `GET /api/ui/team/runs/<id>` has everything.
- `400` comes with `invalid_conversation`, `invalid_before`, or `conversation_filter_alone` when `bot` or `state` is there too.

#### The CSRF Header

All mutating `POST /api/ui/*` routes except `POST /api/ui/auth` and `POST /api/ui/pair` require the per-session `X-Jeo-Csrf-Token` header. Browsers get it from `POST /api/ui/auth` or `POST /api/ui/pair` and keep it in `localStorage`, so that a reload needs no new sign-in. It is worthless without the `HttpOnly` cookie. `GET /api/ui/state` returns it only to clients that send the bearer token.

### SSE Live Stream

`GET /api/ui/events` (optional validated `?bot=<slug>` query scoping `snapshot.evolve` and `evolve_update` to the selected bot; invalid slug returns `400`, unknown bot returns `404`) streams server-sent events with automatic exponential-backoff reconnection in the browser:

- Event types: `snapshot` (includes `evolve`, `orch`, `backends`, `sessions`, `channels`, `rooms`, `team`, `ingress_paths`), `task_update`, `needs_confirm`, `bot_update`, `orch_update` (sessions, channels, rooms and team), `evolve_update` (includes `bot`), `ping`.
- When you open a chat with another bot, the page closes the stream and opens `/api/ui/events?bot=<slug>` for the new bot. It ignores an `evolve_update` of another bot.
- Uses short SQLite WAL reads only (`state.db` and `kg.db` handles are dropped strictly before writing frames or sleeping).
- Checks session validity before every emitted frame (including `evolve_update`) so logout immediately closes active cookie SSE streams.
- Performs non-blocking disconnect detection so closed tabs promptly release their `MAX_SSE_CONNS` slot.

### How Prompts Reach the AI Programs

- The model list of the page comes from `GET /api/ui/providers`. A choice is stored as `router:<profile>`, `agent:<kind>/<model>` for a program with a sign-in of its own, or `pinned:<provider>/<model>` for a provider with a key and for a local model. Programs without a sign-in are left out.
- `router:<profile>` as the setting of a bot lives only as long as JeoBts runs. As the choice of a conversation it is stored.
- `opencode` can only change files. It has no verified read-only mode, so it does not answer messages.
- **What other programs on this computer can see**: `claude`, `codex`, `pi` and `jeo chat` get the prompt through **stdin**. Programs that cannot do that without a terminal get it as an **argument** (`agy` with `-p=<prompt>`, `jeo launch`, `gemini -p`, `opencode run -- <prompt>`), and arguments are visible in `ps`. Do not put secrets into prompts for these programs.

### Live Sync with `jbs tui` & `state.db` v11

`jbs ui` and `jbs tui` share SQLite WAL `state.db` at `SCHEMA_VERSION = 11` (sessions, tasks, team runs and paired devices; isolated from `kg.db` v1) for live cross-surface visibility and execution:

- **Dry-run isolation (`only_dry_run`)**: a `--dry-run` executor claims only tasks persisted with `--dry-run`, leaving live queued tasks untouched in `queued`.
- **Atomic claim + lease**: task claims and leases are acquired atomically inside SQLite `BEGIN IMMEDIATE` transactions.
- **Orderly stop & periodic stale-task recovery**: on macOS and Linux, `Ctrl+C` or `SIGTERM` makes `jbs ui` stop taking new requests, wait up to 10 seconds for open ones and up to 10 seconds for its running tasks, and then cancel what is left. Work owned by another executor is not touched. A second `Ctrl+C` exits at once, and so does any stop on Windows. Tasks left `running` by a sudden exit are cleaned up by the periodic dead-PID / expired-lease check of the next running `TaskExecutor`.
- **Both ways**: a running `jbs tui` polls `latest_task_event_id` (~500 ms) via short SQLite WAL reads and refreshes tasks plus the `NeedsConfirm` inbox when the watermark advances, so tasks and confirmation requests created in the Web UI appear automatically without manual `/tasks` refresh.
- Not stored in `state.db`: a router profile such as **Fast** as the setting of a bot, and what **Hide older messages** hides (`reset_after_task_id`). Both are gone after a restart.

> Note: Task state/queue bounds mirrored with `rattle/crates/task_fsm` are verified via static parity checks and Rust tests; `rattleCompilerExecuted: false` on macOS `arm64`.
