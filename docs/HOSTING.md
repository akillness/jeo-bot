# Use JeoBts on Your Phone and Keep It Running

[English](./HOSTING.md) · [한국어](./HOSTING.ko.md)

JeoBts runs on one computer: your Mac, a Windows PC or a Linux machine. Your bots, files and keys stay there. Your phone, your tablet and your other computers open the same page and talk to the same bots.

- [Use on your phone](#use-on-your-phone): one press on the computer, one scan with the phone
- [Other ways to connect](#other-ways-to-connect): your own domain, another tunnel, SSH
- [Keep JeoBts running](#keep-jeobts-running) when no terminal window is open
- [Your devices](#your-devices): what they may do, and how to remove one
- [Security](#security), [problems](#problems-and-what-to-do) and [removing everything](#remove-everything)

You need an installed `jbs`. See [Installation](../README.md#installation).

## Use on your phone

New in 0.0.5.

JeoBts uses [Tailscale](https://tailscale.com), a free app for private use. It connects your own devices privately, wherever they are. JeoBts sets up the address for you.

![Connecting a phone: one button makes a QR code, and after the scan the phone appears in the list of devices](./assets/ui-phone.gif)

### What you need

- **Tailscale on the computer that runs JeoBts and on the phone.** Get it at [tailscale.com/download](https://tailscale.com/download). On the computer you need version 1.52 or newer.
- **The same Tailscale account on both.** Sign in once on each device and switch Tailscale on.
- **JeoBts is running on the computer.** The computer must be switched on, awake and online whenever you use the phone.

JeoBts on the phone is a web page with its own icon. It is not in the App Store or on Google Play. It sends no push notifications: open it to see what waits for you.

### Connect a phone

1. On the computer, open JeoBts and press **Use on your phone** in the list.
2. Read the line about the name of your computer. It is explained in [Who can see what](#who-can-see-what).
3. Press **Connect my phone**. JeoBts makes the address. This takes a few seconds.
4. If Tailscale is not on your phone yet, a first code leads to its download page. Install it, sign in with the same account, then press **My phone is ready** on the computer.
5. Point the camera of the phone at the QR code and open the link.
6. The computer shows that the phone is connected. Press **Done**.

A code connects one device and is valid for 5 minutes. After that, a new one appears by itself. If you wait very long, press **New code**. If the camera does not help, type the address and the code that are shown with the picture. Capital letters and the dash do not matter.

The first time can take a minute until the page opens on the phone. The phone stays signed in for 30 days.

If you started JeoBts in a terminal window, the page tells you that it stops with that window. **Keep it running** shows the command that changes this. See [Keep JeoBts running](#keep-jeobts-running).

### iPhone and iPad

After the scan, Safari asks how you want to use JeoBts. Choose first, because the app on the home screen and Safari have separate sign-ins.

**Put it on the home screen** is the better choice for every day:

1. Tap **Share**.
2. Choose **Add to Home Screen**.
3. Open **JeoBts** from the home screen and tap **Paste code**.

The code was copied for you. If the phone cannot paste it, type it. It is valid for about 5 minutes.

**Just open it here** connects Safari and shows your bots at once.

The icon on the home screen can show how many things wait for you. Open JeoBts from the home screen, then **This phone** in the list (**This device** on an iPad), and switch on **Show the number on the icon**. When you are asked about notifications, allow them: the number needs this. It changes only while JeoBts is open.

### Android

1. Scan the code. The phone connects by itself and opens the conversation that is open on the computer.
2. When JeoBts asks "Put JeoBts on the home screen?", tap **Install**. You can also do it later: open the menu of Chrome and choose **Install app** or **Add to Home screen**.

### A tablet or another computer

A tablet connects like a phone. For a second computer, install Tailscale there too, with the same account. On the computer that runs JeoBts, open **Use on your phone** and press **Copy link**. If you have just connected a phone, press **Connect another device** first. Send the link to yourself and open it on the other computer.

You can then install the page there, so that it has its own icon and window:

| Device | How to install |
|---|---|
| Mac | Safari: File > Add to Dock. Chrome or Edge: install icon in the address bar |
| Windows | Edge or Chrome: install icon in the address bar |
| Linux | Chrome, Edge or Chromium: install icon in the address bar |

This also works on the computer that runs JeoBts, with `http://127.0.0.1:4789`.

### From the terminal: `jbs mobile`

`jbs mobile` does the same as the button. It suits a computer without a screen, or people who like the terminal. JeoBts must be running. If it is not, the command offers to start it in the background.

```bash
jbs mobile
```

It tells you about the name of the computer and asks before it goes on. Type `y` and press Enter. Then you see something like this, with a QR code below it:

```text
Making the address... This takes a few seconds.

Address:  https://my-mac.example.ts.net
Code:     ABCDE-FGHJK   (valid for 5 minutes, works once)

Scan the code with the camera of your phone. Tailscale must be on there, with the same account.
```

The command waits until the phone is there and prints `Connected: iPhone`. `Ctrl+C` stops the waiting, not the phone access.

| Command | What it does |
|---|---|
| `jbs mobile` | Switches phone access on and shows a code. Run it again for every further device. |
| `jbs mobile status` | Shows whether it is on, the address and the devices |
| `jbs mobile off` | Shuts the phones out at once. Works also while JeoBts is not running or does not answer. |

`jbs mobile status` prints, for example:

```text
Phone access: on
Address:      https://my-mac.example.ts.net
Only my Tailscale account: yes
Devices:      iPhone, last used today 16:11
```

| Option | What it does |
|---|---|
| `--yes` | Agrees to the public list of names without a question. Needed where nobody can answer, for example in a script. |
| `--no-wait` | Shows the code and ends |
| `--plain` | No colours. Some phones then read the QR code only on a dark background. |
| `--korean` | Texts in Korean |
| `--json` | For scripts: prints the state as JSON, with `code` and `url` after a start. Asks nothing and does not wait. |
| `--port <n>` | The port of JeoBts, if the command does not find it |
| `--token-file <path>`, `--token-env <VAR>` | The token of JeoBts, if you started it with your own |

The command ends with exit code `0` when it is done and `1` when something is left to do. The text says what.

### Who can see what

- **The name of your computer becomes public, for good.** Every secure address on the internet is written into a public list, and nobody can take it back. For JeoBts that is the name of your computer in Tailscale, such as `my-mac.example.ts.net`. Nobody can open JeoBts with the name alone. If the name tells too much, rename the computer in Tailscale **before** you press **Connect my phone**.
- **Only your own Tailscale account gets in.** Everybody else gets one sentence: "This page is private." This is the switch **Only my Tailscale account**, and it is on from the start. If you switch it off, other people of your Tailscale network see the sign-in page. They still need a code.
- **Nobody on the open internet gets in.** JeoBts never uses Tailscale Funnel, which would open the address to everybody. If Funnel is on for this address, JeoBts turns those visitors away and tells you.
- **Your bots and files stay on your computer.** The phone is only a window to it.

### Switch it off

Press **Switch phone access off** at the bottom of **Use on your phone**, then **Switch off**. Or run:

```bash
jbs mobile off
```

Your phones are shut out at once. JeoBts removes only the entry that it made in Tailscale. Other addresses that you offer with Tailscale stay as they are, so do not use `tailscale serve reset` for this. That command deletes all of them.

`jbs mobile off` also works when another program answers in place of JeoBts, or when JeoBts was started with another token. The command says what it could not do:

- If the entry in Tailscale could not be removed, it shows you the command for that.
- An entry under an earlier name of your computer stays in Tailscale. It leads nowhere.
- A JeoBts that was started with `--public-origin` keeps that address open until you end it. Start it again without that option.

The devices stay in the list. They work again when you switch on the same address. To keep a device out for good, [remove it](#remove-a-device).

### When it does not work

**On the computer.** The page always names one problem and one next step. `jbs mobile` says the same in the terminal. If phone access was on and its address does not fit any more, for example because the computer has a new name, the row **Use on your phone** shows "Needs a look". JeoBts checks this when it starts, when you open the page, and about once an hour. While Tailscale is not ready yet, it looks once a minute.

| What the page says | What to do |
|---|---|
| Tailscale is missing on this computer | Press **Get Tailscale**, install it and sign in. |
| Tailscale is too old | Press **Get the new version**. You need 1.52 or newer. |
| Tailscale is not running | Open the Tailscale app. On Linux, run the command that is shown. |
| Tailscale is switched off | Switch it on in the Tailscale menu. On Linux, run the command that is shown. |
| Nobody is signed in to Tailscale | Sign in, with the same account as on the phone. |
| This computer waits for approval | An admin of your Tailscale network has to approve it. **Open the list of computers** leads there. |
| Another Windows user is using Tailscale | Sign that user out of Tailscale. |
| One click at Tailscale is missing | Press **Open the Tailscale page** and agree. Only the owner or an admin of the network can. You need this once. "Funnel" on that page can stay off. |
| Tailscale does not listen to this user | Run the command that is shown once, then press **Try again**. |
| No free port | The ports 443, 8443, 9443 and 10443 are all in use. Free one, or press **Other ways**. |
| JeoBts already has an address | You saved another address earlier. Press **Keep it and show the code**, or **Change to Tailscale**. After a change, devices of the old address connect again with a new code. |
| The address was set at the start | JeoBts was started with `--public-origin`. Start it again without that. |
| This computer has a new name | Press **Use the new name**. The new name becomes public too, and phones scan a new code. |
| Tailscale uses another account now | Press **Use this account**. Phones with the earlier account are refused. |
| JeoBts moved to another port | Press **Repair**. |
| Phones use the other JeoBts window | JeoBts is open twice. Press **Open it** to go to the other one. |
| The address was removed from Tailscale | Press **Switch it on again**. |
| This address is open to the whole internet | Tailscale Funnel is on. Press **Make it private**, or do what is shown there. |
| Tailscale hides who is visiting | Tailscale also passes visitors on in a way that hides their account. Do what is shown there. |
| That did not work | Read the message of Tailscale and press **Try again**. |

When Tailscale itself has to be changed, leave the page open. It goes on by itself.

**On the phone.** A tablet or another computer says "device" instead of "phone".

| What you see | What to do |
|---|---|
| The page does not open after the scan | Switch Tailscale on, on the phone. Check that it uses the same account. The first time can take a minute. |
| "This page is private.", or "Tailscale on this phone uses another account than your computer." | Sign in to Tailscale on the phone with the account of the computer. |
| "This phone is offline." | The phone has no internet connection. |
| "Your computer does not answer." | Wake the computer. Check Tailscale on the phone, and that phone access is still on. |
| "Your computer is on, but JeoBts is not running there." | Start JeoBts on the computer. |
| "This phone is not connected any more. Scan a new code on the computer." | It was removed, or its 30 days are over. Open **Use on your phone** on the computer and scan a new code. |
| "This code is wrong, used or expired." | Scan the code that the computer shows now. A restart of JeoBts also ends old codes. |
| "Too many attempts." | Wait a minute. JeoBts allows 10 attempts per minute, for all devices together. |
| JeoBts on the home screen of an iPhone asks for a code, although Safari is connected | This is normal. The two have separate sign-ins. Use a new code. |

After a break, the phone connects again by itself. **Try now** does it at once.

## Other ways to connect

Use this part if you do not want the button: you have your own domain, you use another tunnel, or you want to set up Tailscale yourself.

Every way works the same. JeoBts listens only on `127.0.0.1`, so no other device reaches it directly. A tunnel on the same computer takes the requests of your devices and passes them on. It needs two things:

- **HTTPS.** The tunnel does that, not JeoBts. Browsers install the page as an app only over HTTPS.
- **The address in JeoBts.** Without it, JeoBts refuses what comes through the tunnel. Only signed [Slack and Discord webhooks](./CHANNELS.md#two-ways-to-receive-messages) work without it.

Choose a private tunnel if you can, where only your own devices can open the address. If everybody on the internet can open it, the sign-in is the only thing that protects JeoBts. Then put a login of the tunnel provider in front of it.

### Save the address and connect a device

1. Set up the tunnel. The parts below show how. Any tunnel works that offers HTTPS and leads to `http://127.0.0.1:4789`.
2. On the computer that runs JeoBts, open **Use on your phone** and press **Other ways to connect** at the bottom.
3. Under **Your own address**, type the host name into **Address of your tunnel**, for example `bots.example.com`, and press **Save**. It works at once, without a restart.
4. Under **Connect a device**, press **Create pairing code**. You see a code like `ABCDE-FGHJK` and a QR code.
5. Scan the QR code with the new device. Or open the address there, type the code and a name, and press **Connect**.

The address looks like `https://bots.example.com` or `https://bots.example.com:8443`. Not accepted are `http://`, a path, an IP address, `localhost` and wildcards.

JeoBts has one address at a time. If phone access through Tailscale is on and you save another address, phone access ends, and JeoBts removes the entry that it made in Tailscale. If it cannot remove it, it says so and names the command that does. The rule **Only my Tailscale account** does not hold for an address that you save here.

### Tailscale by hand

Run this once on the computer that runs JeoBts. Use your own port if you changed it:

```bash
tailscale serve --bg 4789
```

If Tailscale asks you to turn on HTTPS, open the link it shows and agree. It then prints an address such as `https://my-mac.example.ts.net`. Save it as described above. If you press **Connect my phone** later, JeoBts finds this entry and uses it.

Do not use `tailscale funnel`. It opens the address to everybody on the internet.

### cloudflared

With a domain at Cloudflare, the program `cloudflared` can connect it to JeoBts. Create a tunnel there and let its host name lead to `http://127.0.0.1:4789`. Then save the host name in JeoBts and [check it](#your-own-domain-and-a-reverse-proxy) with the two commands of the next part.

- Everybody on the internet can open such an address. Put a login in front of it with Cloudflare Access.
- Do not use the free test addresses that end in `trycloudflare.com`. They change with every start, and they do not pass on the live messages of the page.

### Your own domain and a reverse proxy

A reverse proxy on the same computer must set `X-Forwarded-For` on every request. Without this header, a stranger can send the local host name instead. JeoBts then takes the request for one from this computer. nginx does not set the header by itself, so add these lines:

```nginx
location / {
    proxy_pass http://127.0.0.1:4789;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_buffering off;
    proxy_read_timeout 1h;
}
```

If your address has a port of its own, write it behind `$host`, for example `$host:8443`.

**Check it.** Run both commands on another device. If you changed the port of JeoBts, change it in the second command too:

```bash
curl https://<your address>/v1/models
curl -H 'Host: 127.0.0.1:4789' https://<your address>/v1/models
```

Both answers must contain `public_origin_forbidden`. An error page of the tunnel or proxy itself is fine too, because then the request did not reach JeoBts. If you see `invalid_api_key` or a list of models, stop the tunnel until the header arrives.

**What JeoBts cannot notice.** It knows a request from outside by the public host name or by one of these headers: `X-Forwarded-For`, `X-Forwarded-Host`, `X-Forwarded-Proto`, `X-Real-IP`, `Forwarded`, `Via`, `CF-Connecting-IP`. A proxy that adds none of them and sends a local host name looks exactly like a program on this computer. Plain port forwarding adds nothing either, so use it only for yourself. Keep your proxy up to date: with Apache before 2.4.54, for example, a caller can have `X-Forwarded-For` removed on the way.

### An SSH tunnel, for a computer without a screen

Settings and pairing codes are only available on the computer that runs JeoBts. If that is a server, bring its page to your own computer with SSH. Use the same port number on both sides:

```bash
ssh -L 4789:127.0.0.1:4789 you@server
```

Keep that terminal open and go to `http://127.0.0.1:4789` in your browser. Sign in with the token of the server. The [background service](#keep-jeobts-running) keeps it in `~/.jeo-bot/daemon.token`; `jbs ui` shows its own in the terminal when it starts. You now have all rights, as if you sat in front of the server.

To connect only a phone, you do not need this. Run `jbs mobile` on the server and scan the code in the terminal.

### Give the address at the start

If you start JeoBts yourself, you can pass the address instead of saving it:

```bash
jbs ui --public-origin https://bots.example.com
```

The option wins over the saved address, and **Use on your phone** cannot change it. `jbs serve --ui` knows it too, but `serve` does not run tasks. The background service has no such option, so save the address on the page.

### What answers on the address

Only the page, a health check (`/healthz`) and the signed Slack and Discord webhooks answer there. `/rpc` and the model proxy (`/v1/models`, `/v1/chat/completions`, `/v1/messages`) refuse every request that comes through a tunnel or proxy, also with a valid key.

## Keep JeoBts running

`jbs ui` works only while its terminal window is open. As a background service, JeoBts starts by itself when you log in.

First see what would happen. This prints the files and commands and changes nothing:

```bash
jbs service install --dry-run
```

If `jbs ui` is still open in a terminal, stop it with `Ctrl+C`. Then install the service:

```bash
jbs service install
```

After a few seconds you see something like this:

```text
Wrote /Users/you/Library/LaunchAgents/com.jeobts.host.plist
JeoBts is running at http://127.0.0.1:4789
Sign in with the token in /Users/you/.jeo-bot/daemon.token
```

Open the address in a browser on the same computer. It asks for the access token. Copy it from the file named in the last line, and never share that file.

| Command | What it does |
|---|---|
| `jbs service install` | Writes the service files and starts JeoBts. Run it again after every update of `jbs`. |
| `jbs service status` | Shows whether it is installed, running and answering |
| `jbs service logs` | Prints the last 100 lines of the log; `--lines 300` prints more |
| `jbs service stop` | Stops it until your next login |
| `jbs service start` | Starts it again |
| `jbs service uninstall` | Stops it and removes the service files. Your bots, token and logs stay. |

- **Another port:** `jbs service install --port 4800`. Without `--port` the service uses 4789, or the port from the last installation. After a new port, open **Use on your phone** once and press **Repair**.
- **`--dry-run`** also works with `uninstall`, `start`, `stop` and `status`. It only prints the commands.
- **The log** is `~/.jeo-bot/logs/host.log`. Things that look like keys or passwords are hidden when you print it with `jbs service logs`.

On macOS and Linux, `stop` first waits up to 10 seconds for open requests and up to 10 seconds for running tasks. Tasks that are still running after that are cancelled.

### macOS

- File: `~/Library/LaunchAgents/com.jeobts.host.plist`
- It starts when you log in and again after a crash.
- A sleeping Mac cannot answer. If you want to reach JeoBts at any time, keep the Mac from sleeping in System Settings.

### Windows

- Files: `%USERPROFILE%\.jeo-bot\service\JeoBts.xml` and `JeoBts.cmd`, and a scheduled task named `JeoBts`
- You do not need administrator rights. The task starts when you log in, and Windows starts it again after a failure.
- A window named "JeoBts host" is open while it runs. Minimize it; closing it stops JeoBts.
- `jbs service stop` ends JeoBts at once and does not wait for running tasks. Look at **Activity** in the list first.

### Linux

- File: `~/.config/systemd/user/jeobts.service` (under `$XDG_CONFIG_HOME` if you set it)
- It starts when you log in and again after a crash.
- It needs systemd. Without systemd, start `jbs ui` with the tool your system uses.
- By default, Linux stops your services when you log out. Run this once to keep JeoBts running, also after a restart without login:

  ```bash
  loginctl enable-linger
  ```

### Variables for the service

A service does not read your shell profile, so it does not see variables such as `SLACK_BOT_TOKEN` that you set there. Write them into `~/.jeo-bot/service.env`, one per line:

```text
# used only by the background service
SLACK_BOT_TOKEN=<your token>
```

On macOS and Linux, make the file private. JeoBts refuses to start with it otherwise:

```bash
chmod 600 ~/.jeo-bot/service.env
```

Then run `jbs service stop` and `jbs service start`.

### After an update

Run `jbs service install` again. This restarts JeoBts with the new version. With Bun or npm, every version has its own program file, so without this step the service keeps starting the old one. `jbs service status` shows a note when that is the case.

An open page then says "JeoBts was updated. Reload to use the new version." Reload it once.

## Your devices

### What a connected device may do

A connected phone can use your bots. It cannot change how JeoBts is set up.

| | Connected device | Computer that runs JeoBts |
|---|---|---|
| Read conversations, tasks, results and settings | Yes | Yes |
| Write to bots and groups, send tasks | Yes | Yes |
| Confirm or cancel tasks, **including changes to files** | Yes | Yes |
| Let a bot work in a project folder | Yes | Yes |
| Start team work, approve or cancel a plan, answer questions about it | Yes | Yes |
| Start a conversation or group, change a conversation, clear a chat | Yes | Yes |
| Delete a conversation or group | No | Yes |
| Add, edit, pause or delete bots | No | Yes |
| Change the team and its members | No | Yes |
| AI accounts, API keys, JEV | No | Yes |
| Post to Slack or Discord, or fetch new messages from there | No | Yes |
| Connect, change, test or start Slack and Discord channels | No | Yes |
| Move a conversation with Slack or Discord to another channel or thread | No | Yes |
| Approve or restore skills, go back to a saved state of the memory | No | Yes |
| Phone access, addresses, pairing codes, background work | No | Yes |
| Remove a device | Only itself | Every device |

Pages that a phone may only read say so: "You can look here. Changes need the computer that runs JeoBts."

- A device can only choose folders that you already gave to that bot.
- The page never shows stored API keys, on any device.
- A device sees your folders in a short form, for example `~/notes` or `.../project`, because a full path contains the name of your account. E-mail addresses in texts are hidden there too, except when you confirm a message from Slack or Discord: that one is shown as it came.
- Signing in with the access token on the address of a tunnel gives the same limited rights as a connected device.

### Remove a device

On the computer that runs JeoBts, open **Use on your phone**. The part **Your devices** shows when each device was last used and until when it stays signed in. Press **Remove**, then **Remove for good**. The device is signed out at once, also if JeoBts is open on it.

On the phone itself, open **This phone** in the list, tap **Remove this phone** and then **Remove**. **Sign out** in **Settings** does the same. After that, the phone needs a new code.

**If you lose a phone:** remove it in JeoBts first. Then remove the phone in Tailscale too, on the [list of your devices](https://login.tailscale.com/admin/machines).

### How long a device stays signed in

- **30 days** after you connected it. After that, scan a new code. You can change this for new devices under **Other ways to connect**, with **Days a new device stays signed in** (1 to 90).
- **A restart of JeoBts** does not sign out connected devices.
- **A new access token does not lock out a device.** If you replace `~/.jeo-bot/daemon.token` and restart JeoBts, connected devices can still read everything. They only have to connect again before they can change something. To shut out a device, always use **Remove**.
- **If you change or clear the address**, devices of the old address stop working, but they stay in the list. They work again when the same address comes back. Stop the old tunnel too: depending on the tunnel, a device could otherwise still read through it.

The browser on the computer itself, where you signed in with the token, stays signed in for 24 hours or until JeoBts restarts.

## Schedules and channels in the background

Two switches let work go on by itself. Both are off at first:

- **Run scheduled jobs while JeoBts is open** stands under **Use on your phone**, then **Other ways to connect**. It runs jobs that you added with `jbs schedule add`. JeoBts looks for due jobs about every 20 seconds. `jbs schedule list` shows the ids of your jobs, and `jbs schedule show <id>` the last answer of one. A scheduled job can never confirm anything for you. Work that needs your OK waits in **Activity**, under **Waits for you**.
- **Listen to the same channels again after a restart** stands under **Settings**, then **Slack and Discord**, as soon as you have a channel. Channels that answer new messages go on by themselves. Put their variables into [`service.env`](#variables-for-the-service). More in [CHANNELS.md](./CHANNELS.md).

They work with the service and with `jbs ui`, but not with `jbs ui --dry-run`, `jbs ui --no-executor` or `jbs serve`.

## Security

- **A connected device can read all your conversations and approve changes to files.** Connect only devices that are yours and that have a screen lock.
- **Remove devices that you no longer use.**
- **Leave "Only my Tailscale account" on**, unless you know every person in your Tailscale network.
- **Do not open a port in your router**, and do not use `--allow-non-loopback` for this.
- **Never send the access token or the file `daemon.token` to anybody.** A new device gets a code.
- **Other services on the same address:** if you offer another service with Tailscale under the same name and another port, your browser sends it the sign-in cookie of JeoBts too. With it, that service could read your conversations, but not change anything. Offer only services there that you trust.
- **A computer that you share:** while JeoBts is not running, a program of another user could take its port and receive what your phone sends. On a shared computer, switch phone access off when you do not need it. `jbs mobile` does not give such a program your token: JeoBts must first prove that it belongs to you. With `--token-file` or `--token-env` there is no such check. `jbs service` checks it too, before it sends you to the page.
- **Other apps that use `jbs serve`** get the key from `jbs proxy-key`, not the access token. `jbs proxy-key rotate` replaces that key.

## Problems and what to do

For the phone, see [When it does not work](#when-it-does-not-work).

| What you see | What to do |
|---|---|
| `port 4789 is already in use` | Stop the `jbs ui` that is still open, or install with `--port 4800`. |
| `the service does not answer on port 4789 yet` | Wait a moment and run `jbs service status`. Then read `jbs service logs`. |
| `another program answers` | Another program uses the port of JeoBts, or it is an older JeoBts. Do not type your token there. End it and run `jbs service install` again, or choose another port: `jbs service install --port 4800`. |
| `the JeoBts service is not installed` | Run `jbs service install`. |
| `service.env can be read by other users` in the log | Run `chmod 600 ~/.jeo-bot/service.env`, then `jbs service start`. |
| The service still runs the old version | Run `jbs service install` again. |
| `public_address_not_saved`, or "Phone access is switched off, so nobody can come in from outside." | Your tunnel works, but no address is saved in JeoBts. Switch on phone access, or save the address, see [Save the address](#save-the-address-and-connect-a-device). |
| `invalid_host`, or "The address of this page is not the one saved in JeoBts." | Save the host name exactly as the tunnel shows it. |
| The address of your own tunnel does not open | Check that the computer is awake, that `jbs service status` says "answering", and that the tunnel runs. |
| There is no install icon | Use the HTTPS address. Some browsers cannot install pages. Use Safari, Chrome or Edge, or stay in a normal tab. |
| "This change needs the computer that runs JeoBts." | Make this change at `http://127.0.0.1:4789` on that computer. |
| Channels or schedules stopped after a restart | Turn on the [two switches](#schedules-and-channels-in-the-background), and check `service.env`. |

This guide was checked with a stand-in for Tailscale. The steps for Windows and for other tunnels were not tried by hand on real devices. If something looks different on yours, please [open an issue](https://github.com/akillness/jeo-bot/issues).

## Remove everything

1. While JeoBts is running, [remove the devices](#remove-a-device) that should not come back.
2. If you saved the address of another tunnel than Tailscale, empty **Address of your tunnel** and press **Save**. Then stop the tunnel.
3. Run both commands:

   ```bash
   jbs mobile off
   jbs service uninstall
   ```

   The first one shuts out your phones and removes the address that JeoBts made in Tailscale. If you set up an entry in Tailscale by hand, JeoBts leaves it there and shows you the command that removes it. The second one stops the background service and removes its files.
4. On the phone, delete JeoBts from the home screen like any other app.

Your bots stay in `~/.jeo-bot`. To remove the program too, see [Update and uninstall](./CLI.md#update-and-uninstall).
