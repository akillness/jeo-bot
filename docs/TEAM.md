# The Bot Team

A team lets several bots share one request. You talk to one bot, the **host bot**. It hands the parts of a request to the **worker bots** that fit best, and gives you one answer.

[English](./TEAM.md) · [한국어](./TEAM.ko.md)

The team is off until you turn it on. While it is off, every bot answers alone.

> This page is about **which bot works**. Which AI model answers is a different setting: see [the model router](./ROUTER.md).

## Start in One Minute

You need a working sign-in or API key first. If you have none yet, run `jbs login`. It shows what you can connect.

### In the Web UI

1. Run `jbs ui` and open the address it prints.
2. Press **+** next to **Chats** and choose **Add a bot**. Under **Starter bots**, tick the bots you want and press **Add the chosen bots**. In a new JeoBts, all of them are ticked already. If you have no host bot yet, include Jeo.
3. The page **Team** opens. Later you find it under **Settings**, and the key `9` opens it too.
4. Turn on **Use the team** and press **Save**.
5. Type a request under **Try it** and press **Show who takes it**. Nothing runs yet. You see which bot would get the work, and why.
6. Press **Run with the team**, or close the page and write to the host bot.

![Team settings: trying out who takes a request, then adding a word to a rule and saving it](./assets/ui-team-settings.gif)

*First step 5: who would take a request, while nothing runs yet. Then a [rule](#rules) gets one more word.*

[The Web UI guide](./WEB_UI.md) explains the rest of the page.

### On the Command Line

```bash
jbs team templates install --all
jbs team enable
jbs team route "research electric cars"
jbs team run "Compare the two offers, then write a reply to the customer"
```

`route` only shows the pick. The output is shortened here:

```text
Nubi (@nubi) takes it.
It is one job. Picked @nubi: matches 'research'. JEV did not answer, so word rules decided.

BOT                 WORDS FIT  NOW
Nubi (@nubi)        67%        ready
Dalkak (@dalkak)    -          ready
```

`run` does the work. It prints each part as it moves on, then the final answer. If the team needs you, it stops and prints the commands you can answer with.

To see the steps without calling an AI model, add `--dry-run`.

## The Starter Bots

| Bot | Korean name | Job | Good to know |
|---|---|---|---|
| Jeo `@jeo` | 제오 | Head secretary | Leads the team: plans and writes the final answer |
| Nubi `@nubi` | 누비 | Researcher | Finds and compares facts |
| Dalkak `@dalkak` | 달칵 | Coder | Read-only until you allow file changes |
| Kkom `@kkom` | 꼼 | Reviewer | Checks text, code and plans |
| Tok `@tok` | 톡 | Messenger | Writes drafts. It never sends anything |
| Jaekkak `@jaekkak` | 재깍 | Scheduler | Makes plans. It has no access to your calendar |
| Memo `@memo` | 메모 | Note keeper | Summaries and minutes |
| Pixel `@pixel` | 픽셀 | Designer | Layout, screens and wording |

Starter bots are normal bots. You can rename them, change their text, or remove them from the team. A bot that already exists keeps its settings when you install the starter bots again. For Korean names, use `jbs team templates install --all --korean`.

You can also use your own bots: choose them on the page **Team** under **Add one of your bots**. A team can have up to 16 worker bots. The host bot cannot be a worker bot at the same time.

## What Happens to a Request

![How a request goes from the host bot through the gate, your rules and a worker bot to one final answer](./assets/diagram-team-flow.svg)

1. **You write to the host bot**, in the Web UI, the terminal UI or the plain chat.
2. **JEV may give an opinion.** This is optional and has a short time limit. Without an answer, plain word rules decide. See [JEV](#jev-an-optional-second-opinion).
3. **The gate decides** who should work:
   - Small talk, or a request that fits no bot: the host bot answers alone, unless you name a bot.
   - One job for one bot: that bot gets it. If that bot may change files, the host bot writes a short plan first. The plan says whether files have to change.
   - Several jobs, or a list with two or more lines: the host bot writes a plan with parts.
4. **Each part gets a bot.** Your rules come first, then the group or the whole team, then the bot that fits best and is free.
5. **The bots work.** Parts that do not depend on each other run at the same time. A part that needs an earlier result waits for it.
6. **You get one final answer.** If something was left out, the answer says so in a list called "Not finished:". JeoBts adds that list itself, so a model cannot leave it out.

If the request had only one part, you get the answer of that bot unchanged.

![Jeo splits one request between three bots and gives a single answer, and How it was done shows what each bot did](./assets/ui-team.gif)

*The same in the chat of the Web UI. A stand-in program wrote the answers for this recording, not a real model.*

In the chat of the Web UI you see one row for each part while the team works. The final answer then takes the place of these rows. Below it stands a line such as "3 bots helped". Press it to open the page **How it was done**: the plan, who did which part and why, and the result of each part.

### When the Host Bot Answers Alone

Only plain messages to the host bot go to the team. It answers alone when you choose something special for a message:

- a certain model, **Change files in a project** or **Ask me before it starts** in the menu **+** at the message field
- **Reply** in the menu of an older answer
- a fixed model, an account or a coding agent in the terminal

In the Web UI, the choice above the message field then ends with "only Jeo answers". Model choices such as **Fast** and the thinking time do not keep the team out.

If the team cannot start for any reason, the host bot still answers and tells you why in one line.

### Hand Over One Message Yourself

**Let the host bring in the team** is on at first. If you turn it off, the host bot answers alone in the chat, and the team works only when you ask for it. To hand over one message, press **+** at the message field, turn on **Give it to the team** and send it.

## How a Bot Is Picked

### Name the Bot Yourself

Write its name with `@` in the request. This beats everything else.

```text
@pixel make the button text clearer
```

Name two or more bots, and the host bot makes a plan with them. The bots you name get the work. The host bot does not answer instead of them, even if the request is small.

If a named bot cannot work right now, for example because it is paused or switched off in the team, you are told so and why. If none of the named bots can work, the host bot answers. If only some of them got a part, the final answer names the others.

In the plain chat, a message that *starts* with `@pixel` goes straight to that bot, without the team.

### Words That Fit

Without a name, JeoBts compares the words of your request with the words of each bot. A bot fits from 30% on. When two bots fit about equally well, the first difference in this order decides:

1. The bot with less work right now
2. The bot with the higher priority
3. The bot that the host bot suggested in its plan
4. The bot that has waited longest for work

These settings decide it. Open a member on the page **Team** to see them. The two sentences, the priority and the number of tasks are under **More settings**.

| Setting | What it does |
|---|---|
| **Good at** | Words that point to this bot. This counts most. Add the words you really use, in every language you use |
| **Ask this bot when** | One sentence about its work. Counts less than "Good at" |
| **Do not ask it when** | Words that count strongly against this bot |
| **Priority (0 to 10)** | Decides between two bots that fit equally well. The default is 5 |
| **Tasks at the same time** | How many parts this bot may work on at once, 1 to 3. The default is 1 |
| **Gets work** | Off: the bot stays on the team but gets nothing |
| **May change files** | See [When the Team Asks You](#when-the-team-asks-you) |

The same on the command line:

```bash
jbs team add nubi --skills "research,compare,market" \
  --use-when "Facts or sources are needed" \
  --avoid-when "code" --priority 7
```

`--skills` replaces the old list. Run `jbs team route "<text>"` afterwards to see the effect.

A bot without words is compared by its description. If the description looks like one of the starter bots, JeoBts suggests the words of that starter bot. Open the member on the page **Team**, press **Use these** and save to make them the bot's own words.

### Rules

A rule sends certain requests to certain bots. Open **Advanced**, then **Rules** on the page **Team**.

- Rules are checked from top to bottom. The first one that fits decides.
- A rule can look at words, at needed skills, at whether files have to change, and at the language (Korean or not).
- Every condition you fill in must fit. In a list of words, one match is enough.
- **Send it to, in this order** takes up to four choices: a group, a bot, the whole team or the host bot. If the first one cannot work, the next one is tried.
- A rule without conditions always fits, so keep it last.

A rule only chooses the bot. It never gives a bot the right to change files.

### Groups

A group is a name for bots that do the same kind of work. It has nothing to do with a group chat. You can write a rule that sends work to the group. For each group you choose who gets the work: the best fit, the suggestion of the host bot, the least busy bot, or everyone in turn.

### Why Was This Bot Picked?

In the Web UI, open the page **How it was done**. Press the line under the answer in the chat, for example "3 bots helped". For older work, open **Activity**, choose **Team work** under **Show** and press the work. **Why these bots?** shows for each part why its bot was picked.

On the command line, one request that the team works on is called a run:

```bash
jbs team why <run>
jbs team why <run> 2
```

The second form compares all bots for part 2.

## When the Team Asks You

### Before Files Change

A bot changes files only when all of this is true:

1. You allowed it on the team: **May change files**, or `--allow-coding`.
2. The bot itself is not read-only.
3. **You confirm the part.** This step is always there. No setting turns it off.

A starter bot such as Dalkak is read-only and has no project folder. Its own folder, `~/.jeo-bot-workspaces/team`, is only for chatting and is refused for code. So give it one of your projects. The folder must exist.

**In the Web UI**, on the computer that runs JeoBts:

1. On the page **Team**, open Dalkak and turn on **May change files**. The page **Edit Dalkak** opens at the setting that is missing. A paired device shows only a note, because it cannot change bots.
2. Under **Access**, choose that it may change files. Under **Project folder for code**, enter your folder, for example `~/projects/my-app`. Save.
3. Saving takes you back to **Team**. Save there too.

**On the command line**, put your own folder into the first command:

```bash
jbs edit dalkak --access worktree-write --coding-workspace ~/projects/my-app
jbs team add dalkak --allow-coding
```

Before the part starts, you see the coding agent, its model, the folder and the full text that the bot will get, word for word. Only your home folder is written as `~`. If that text contains words from another bot, or the conversation before it contains text from a Discord or Slack channel, the card says so. Read those words as information, not as orders.

**What you confirm is what runs.** The agent, the model, the folder and the other settings of the bot stay as the card was made, also if you edit the bot before you answer.

- If the agent on the card cannot start, the part ends and nothing is changed. No other agent takes over.
- If the card says "the coding agent that is signed in when it starts", you leave the choice open: JeoBts picks an agent at the start, with the settings that the bot had when the card was made.
- Taking something away always counts. If you pause the bot, make it read-only or remove one of its tools before the start, the part has to do without it or ends.
- The bot's personality text, its skills and its memory are read when the part starts.

| Where you are | How you confirm |
|---|---|
| Web UI | Press an answer on the card in the chat, or on the page **Activity** under **Waits for you** |
| Terminal UI | Type `/confirm <task id> <n>`. In the tasks view (`F2`), you can also choose the task and press the number of your answer |
| Plain chat | `/confirm <task id> <n>` |
| Command line | `jbs tasks confirm <task id> <n>`, then `jbs team show <run> --wait` |

A part that changes files has three answers. On the web page they have shorter names than in the other places:

| Answer | What happens |
|---|---|
| `1` "Go ahead" (elsewhere "Proceed as requested") | The bot does the part |
| `2` "Only test it, change nothing" (elsewhere "Run read-only / dry-run instead") | You see a short sample text. No coding agent starts and no file changes. The part counts as **not done**, and the final answer says so |
| `3` "Cancel this task" (elsewhere "Cancel task") | The part is not done |

You confirm the part once, before it starts. After that, the bot may change several files in that folder without asking again.

A bot that may not change files answers in text instead, and the final answer says so.

JeoBts also asks first when a request contains a risky phrase such as `rm -rf`, `drop table`, `force push` or `npm publish`, even if no file would change. A part that changes no files, whatever the reason for the question, has only two answers: with `1` the bot goes ahead, and `2` cancels the part.

### Before a Plan or a Step Starts

**Ask me first** on the page **Team** has three choices:

- **Only before files are changed** (the default)
- **Before every plan starts**: you see all parts, then press **Start this plan** or run `jbs team approve <run> --wait`
- **Before every single step**: each part waits for you

When you start a plan, each part stays with the bot you saw there, as long as this bot may still do the part and is free. Otherwise the part goes to another bot. In a [group](#groups) that gives work to the least busy bot or to everyone in turn, the bot is chosen when the part starts.

### A Question About a Part

Sometimes a part stops and needs your decision. In the Web UI, the question stands in the chat and on the page **Activity**.

| Question | Your answers |
|---|---|
| "It is unclear whether this worked, and files may have changed." Look at the files first | **It worked** (`done`), **Try again** (`retry`), **Leave it** (`stop`) |
| "This part changes files, and no bot may do that right now." Give a bot the right first, or leave it | **Try again** (`retry`), **Leave it** (`stop`) |

```bash
jbs team resolve <run> 2 retry --wait
```

In the terminal UI and the plain chat, use `/team 2 retry`. `/team` alone shows what is open, `/team approve` starts a plan, and `/team cancel` stops the run.

Work that changes files is never repeated on its own. Only you can start it again.

## Limits

You can change most limits under **Advanced**, then **Limits and planning**.

| Limit | Default | Allowed |
|---|---:|---|
| Parts per request | 5 | 1 to 8 |
| Parts at the same time | 3 | 1 to 3 |
| Extra tries per part, with another bot | 1 | 0 to 2 |
| Seconds per part | 180 | 30 to 600 |
| Rest after failures in a row | 2 | 0 to 10, 0 means never |
| Seconds of rest | 120 | 10 to 1800 |

These limits are fixed:

- A request can have up to 20,000 characters.
- Up to 5 runs can be open at once. Runs that wait for you count too. After that, the host bot answers alone and tells you which runs are waiting.
- One of the four task slots always stays free, so you can still chat while the team works.
- A run also has a total work time, based on "Seconds per part". Time in which it waits for you does not count.
- A run in which nothing happens for 24 hours is closed.

An extra try happens only when a bot gives no usable answer, for example an empty one, or when its sign-in or provider has trouble.

**Limits and planning** also decides how the team works:

| Setting | At first | What it does |
|---|---|---|
| **Who gets the work** | The best fit, then the least busy | The same four choices as in a [group](#groups) |
| **Who splits the request** | The host bot writes a plan | The other choice only splits lists, without a model. Then no part can change files |
| **The host writes one final answer from the parts** | On | Off: you get the answers of the parts one after another |
| **The host steps in when no bot can take a part** | On | Off: nobody does such a part |
| **Bots remember what they did for the team** | Off | Off keeps text from web pages and other bots out of their long-term memory |

Under **Advanced**, **Instructions**, you can tell the host bot in your own words what to keep in mind, **For the plan** and **For the final answer**. For example: "at most ten lines".

## JEV, an Optional Second Opinion

JEV is a small decision service that can run on your computer. The team can ask it which bot fits a request, and whether a request holds one job or several.

**You do not need JEV.** The switch **JEV helps pick** is on by default, but if no JEV service answers in time, plain word rules decide and nothing else changes. JEV gets 300 ms at most.

Choose how much it counts under **Advanced**, **How JEV counts**, or on the command line:

```bash
jbs team jev assist
```

| Mode | Command | What it does |
|---|---|---|
| Off | `off` | JEV is not asked. On the page, switch **JEV helps pick** off |
| Watch | `watch` | JEV is asked, but its answer changes nothing. Good for comparing first |
| Assist (default) | `assist` | JEV adds points to bots that are already allowed to do the work |
| Strict | `strict` | A clear JEV answer decides among the allowed bots. It works like Assist until the JEV model is calibrated |

In every mode, a bot you named and your rules win over JEV. JEV cannot add a bot to the team, allow file changes or skip your confirmation.

The team has its own JEV switch. It does not depend on the page **JEV** in the settings of the Web UI.

**Where your data goes.** JeoBts sends JEV a shortened version of the request, plus the job titles and "Ask this bot when" texts of the bots. If a bot has neither, its name and description are sent. Passwords, keys and personal data that JeoBts recognizes, such as email addresses, are removed first, and file paths are cut off. The address of JEV must be on this computer. If you set up your JEV service to use an online model, that service sends the request on to that model. If you do not want that, choose `off`.

Below a certain confidence, an answer of JEV does not count. At first this is 45%. You can change it with **Lowest JEV confidence that counts (%)**.

For the technical side, see [Self-Evolving Architecture](./SELF_EVOLVING.md).

## Correct a Pick, Read the Report

If the wrong bot got a part, say so. Open the page [How it was done](#why-was-this-bot-picked), open **Result** at that part and choose the right bot under **Was another bot better for this?**, or run `jbs team correct <run> <item> <bot>`. Write `host` when the host bot should have done it. This does not start anything again. It only counts in the report. Test runs do not count.

```bash
jbs team report
```

In the Web UI, you find the same report on the page **Team** under **Advanced**, **How well the picks work**. It shows how often JEV and the word rules picked the same bot, and how often each was right in the parts you corrected. Agreeing is not being right: only your corrections show who was right.

You can also check the picks with a list of your own requests. Write a text file with one request per line: the expected bot, a tab, then the request.

```text
nubi	research electric cars
tok	write a mail to the landlord
host	hi
team	compare the offers and write a reply
```

```bash
jbs team eval --file my-requests.tsv
```

Use `host` when the host bot should answer alone, `team` when several bots should work, and `tok|memo` when both bots are fine.

After a correction, the best fix is usually a better word under **Good at**, or a rule.

## All `jbs team` Commands

Bot names work with or without `@`. Add `--json` to get output for scripts.

### Settings

| Command | What it does |
|---|---|
| `jbs team` | Shows the members, what they can do right now, and open runs |
| `jbs team enable`, `jbs team disable` | Turns the team on or off. Turning it off cancels open runs |
| `jbs team host <bot\|none>` | Chooses the host bot |
| `jbs team add <bot>... [options]` | Adds bots, or changes their settings on the team |
| `jbs team remove <bot>...` | Takes bots off the team. The bots themselves stay |
| `jbs team templates` | Lists the starter bots |
| `jbs team templates install <id>...` | Adds the chosen starter bots. `--all` adds all, `--korean` uses Korean names |
| `jbs team jev [off\|watch\|assist\|strict]` | Shows or changes how much JEV counts |

Options of `jbs team add`:

| Option | What it does |
|---|---|
| `--skills <a,b>` | Words that point to this bot |
| `--title <text>` | Job title |
| `--use-when <text>`, `--avoid-when <text>` | When to ask it, and when not |
| `--priority <0-10>` | Decides between equal bots |
| `--max-parallel <1-3>` | Tasks at the same time |
| `--allow-coding`, `--no-coding` | May change files or not. You still confirm each part that changes files |
| `--on`, `--off` | Gets work or not |
| `--mode <mode>` | How its work runs, for example `router:fast` |

### Runs

| Command | What it does |
|---|---|
| `jbs team route "<text>"` | Shows who would take a request and whether an AI is connected. Nothing runs |
| `jbs team run "<text>"` | Lets the team do it. Waits until it is done or needs you |
| `jbs team runs [--limit <n>]` | Lists the newest runs |
| `jbs team show <run> [--full] [--wait]` | Shows one run. `--wait` keeps working on it |
| `jbs team why <run> [item]` | Shows why each bot was picked |
| `jbs team approve <run> [--wait]` | Starts a plan that waits for you |
| `jbs team resolve <run> <item> <done\|retry\|stop> [--wait]` | Answers a question about a part |
| `jbs team cancel <run> [--reason <text>]` | Stops a run. In the Web UI: **Stop** in the chat, or **Cancel team work** on the page **How it was done** |
| `jbs team correct <run> <item> <bot\|host>` | Says who should have had a part. Nothing runs again |
| `jbs team report` | Shows how well the picks work |
| `jbs team eval [--file <tsv>] [--jev]` | Checks the picks with a list of requests |
| `jbs team help` | Shows the built-in help |

`jbs team run` also takes `--dry-run` (no AI model is called), `--no-wait` (starts the run and returns) and `--session <id>` (adds the answer to a chat session).

A run needs a JeoBts process that does the work: `jbs ui`, the terminal UI, or a command that waits. With `--no-wait`, one of them must be open, or run `jbs team show <run> --wait` later. Runs are stored, so they continue after a restart. To keep JeoBts running in the background, see [Hosting](./HOSTING.md).

## The Settings File

All settings on the page **Team** are stored in `team.json` in the JeoBts folder, normally `~/.jeo-bot/team.json`. The page is the easier way to change them. Rules, groups, limits, instructions and the "Ask me first" setting have no command, so without the Web UI you edit them here.

Fields you leave out get their default value. A shortened example:

```json
{
  "version": 1,
  "enabled": true,
  "host_slug": "jeo",
  "auto_delegate": true,
  "approval": "coding_only",
  "workers": [
    { "slug": "nubi", "title": "Researcher", "skills": ["research", "compare"] },
    { "slug": "tok", "title": "Messenger", "skills": ["mail", "reply"], "priority": 7 },
    { "slug": "kkom", "title": "Reviewer", "skills": ["review", "check"] }
  ],
  "pools": [
    { "name": "writers", "workers": ["tok", "kkom"], "lb": "auto" }
  ],
  "rules": [
    {
      "name": "Customer mail",
      "when": { "keywords": ["customer", "refund"] },
      "send_to": ["writers", "@nubi", "host"]
    }
  ]
}
```

| Field | Values |
|---|---|
| `auto_delegate` | `true`: the host bot may bring in the team in a chat. `false`: the team works only when you ask for it |
| `approval` | `coding_only`, `plan` or `every_item` |
| `planner` | `llm`: the host bot writes the plan. `rules`: only lists are split, without a model. Then no part can change files |
| `routing`, and `lb` in a group | `auto`, `host_pick`, `least_busy` or `round_robin` |
| `pools` | Groups, up to 8 |
| `rules` | Rules, up to 16. `when` takes `keywords`, `skills`, `wants_coding` (`true` or `false`) and `lang` (`ko` or `other`) |
| `send_to` | Up to 4: a group name, `@bot`, `team` or `host` |
| `use_jev`, `jev_mode`, `min_confidence_pct` | The JEV switch, its mode (`shadow`, `advisory` or `enforce`) and the lowest confidence that counts |
| `synthesize` | `true`: the host bot writes one final answer. `false`: you get the answers of the parts one after another |
| `fallback_to_host` | `true`: the host bot does a part that no other bot can take |
| `save_to_memory` | `false` (default): bots do not keep team work in their long-term memory |
| `host_instructions`, `synthesis_instructions` | Your own words for the plan and for the final answer, up to 2,000 characters each |

Do not write passwords or keys into this file. JeoBts refuses to save them. After you edit the file by hand, run `jbs team`: it reports a mistake if there is one. The chat reports it too.

## Who Can Reach the Team

- **You**, on this computer: everything.
- **Your paired phone or other device**: it may start runs, answer questions, confirm, cancel and correct a pick. It may not change the team settings or add starter bots. See [how to pair a device](./HOSTING.md).
- **People who write in Discord or Slack**: they do not reach the team. If a channel is connected to your host bot, that one bot answers alone.
- **Schedules, group chats (rooms) and other apps that use the proxy** (`jbs serve`): they talk to the bot you chose, not to the team.

There is one more safety rule for Discord and Slack. A person in a channel may write anything, so JeoBts lets them reach only chat **without tools**: the agents `claude`, `pi` and `jeo`, or an API provider. A bot that is fixed to another agent, such as `codex` or `gemini-cli`, refuses the message. Give the bot one of the allowed agents, or leave its model on automatic. See [Discord & Slack Channels](./CHANNELS.md).

## Problems and What to Do

| What you see | What to do |
|---|---|
| The host bot answers alone, but you expected the team | Run `jbs team route "<text>"`. It shows the reason and how well each bot fits. Add words under **Good at**, or name the bot with `@` |
| Nothing goes to the team during chat | Check that the team is on, that you write to the host bot, and that **Let the host bring in the team** is on. Look above the message field: a choice that ends with "only Jeo answers" keeps the team out. Remove it with **x** |
| "The team is off, so nothing goes this way yet" | Run `jbs team enable` |
| The wrong bot gets the work | Look at `jbs team why <run>`. Then change the words, the priority, or add a rule |
| A bot is "Paused" | Open the bot on the page **Team** and press **Resume**, or run `jbs edit <bot> --resume` |
| A bot is "Resting" | It failed twice in a row. It comes back on its own. Other bots work in the meantime |
| "Sign-in or service trouble" or "Sign-in needed" | Check the sign-in with `jbs auth status`, then sign in again with `jbs login` |
| "No AI is connected" | Nothing is signed in, there is no API key and no local model. Run `jbs login`, or press **Connect an AI** on the page **Team** |
| "The router does not use the connected AI" | You are signed in, but `router.json` does not name that AI. Run the command that `jbs team` shows, for example `jbs provider select codex-cli`, or press **Choose an AI** on the page **Team** |
| The coder writes text and changes no files | It may not change files, or **Who splits the request** is set to split only lists. See [Before Files Change](#before-files-change) |
| The coder cannot find your project | It works in another folder, or the folder was renamed. Set yours under **Project folder for code** where you edit the bot, or with `jbs edit <bot> --coding-workspace <folder>` |
| The work stands still | It probably waits for you. Look at the page **Activity** under **Waits for you**, or run `jbs team show <run> --wait` |
| "nothing was changed, because this project folder cannot be used" | The project folder of the coder was moved, renamed or deleted. Set the right one with `jbs edit <bot> --coding-workspace <folder>`, then ask again |
| "it could not start, so nothing was changed" | The bot was signed out, or one of its settings no longer fits. Check with `jbs auth status`, sign in with `jbs login`, then ask again |
| "team.json cannot be used" | There is a mistake in the [settings file](#the-settings-file). The text in brackets says what is wrong. Until you fix it, every bot answers alone |
| "This page only watches. Nothing starts here." | This `jbs ui` was started with `--no-executor`, or you use `jbs serve`. Start `jbs ui` without that option |
| "Too many runs are open" | Finish or cancel runs that wait for you: `jbs team runs`, then `jbs team cancel <run>` |
| "… could not plan this request, so one bot got all of it" | The host was asked to split the request but gave no usable plan. Ask again, name the bots with `@`, or give the host a stronger model |
| The answer has a "Not finished" list | Those parts failed or were skipped. `jbs team show <run> --full` shows the details |
| "No JEV answers on this computer" or "JEV does not answer right now" | The team works without it. To stop asking, run `jbs team jev off` |
