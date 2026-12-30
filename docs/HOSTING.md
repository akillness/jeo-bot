# Run JeoBts All the Time and Use It from Other Devices

[English](./HOSTING.md) · [한국어](./HOSTING.ko.md)

JeoBts runs on one computer: your Mac, a Linux machine or a Windows PC. Your bots, files and keys stay there. Your phone, tablet and other computers open the same [Web UI](./WEB_UI.md) in a browser.

Four steps, and you can stop after any of them:

1. [Keep JeoBts running](#1-keep-jeobts-running) in the background.
2. [Make it reachable](#2-make-it-reachable) through a private tunnel.
3. [Pair each device](#3-pair-a-device) with a code.
4. [Install the page as an app](#4-install-the-page-as-an-app) on the phone or desktop.

Good to know before you start:

- **This is a web page that you put on the home screen.** It is not an app from the App Store or Google Play.
- The computer that runs JeoBts must be switched on, awake and online. When it is off, the app still opens, but it shows no data.
- JeoBts sends no push notifications. Open the app to see what is waiting for you.
- You need an installed `jbs`. See [Installation](../README.md#installation).
- For this version, the steps for Windows, phones and tunnels were not tried by hand on real devices. If something looks different on yours, please [open an issue](https://github.com/akillness/jeo-bot/issues).

| Computer that runs JeoBts | Background service | Devices that use it |
|---|---|---|
| macOS | launchd agent | iPhone and iPad, Android phones and tablets |
| Linux | systemd user unit | Any computer with a current browser |
| Windows | Scheduled task | |

## 1. Keep JeoBts running

`jbs ui` works only while its terminal is open. The service starts JeoBts by itself when you log in.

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

Open the address in a browser on the same computer. It asks for the access token. Copy the token from the file named in the last line, and never share that file.

| Command | What it does |
|---|---|
| `jbs service install` | Writes the service files and starts JeoBts. Run it again after every update of `jbs`. |
| `jbs service status` | Shows whether it is installed, running and answering |
| `jbs service logs` | Prints the last 100 lines of the log; `--lines 300` prints more |
| `jbs service stop` | Stops it until your next login |
| `jbs service start` | Starts it again |
| `jbs service uninstall` | Stops it and removes the service files. Your bots, token and logs stay. |

- **Another port:** `jbs service install --port 4800`. Without `--port` the service uses 4789, or the port from the last installation.
- **`--dry-run`** also works with `uninstall`, `start`, `stop` and `status`. It only prints the commands.
- **The log** is `~/.jeo-bot/logs/host.log`. Things that look like keys or passwords are hidden when you print it with `jbs service logs`.

On macOS and Linux, `stop` first waits up to 10 seconds for open requests and up to 10 seconds for running tasks. Tasks that are still running after that are cancelled.

### macOS

- File: `~/Library/LaunchAgents/com.jeobts.host.plist`
- It starts when you log in and again after a crash.
- A sleeping Mac cannot answer. If you want to reach JeoBts at any time, keep the Mac from sleeping in System Settings.

### Linux

- File: `~/.config/systemd/user/jeobts.service` (under `$XDG_CONFIG_HOME` if you set it)
- It starts when you log in and again after a crash.
- It needs systemd. Without systemd, start `jbs ui` with the tool your system uses.
- By default, Linux stops your services when you log out. Run this once to keep JeoBts running, also after a restart without login:

  ```bash
  loginctl enable-linger
  ```

### Windows

- Files: `%USERPROFILE%\.jeo-bot\service\JeoBts.xml` and `JeoBts.cmd`, and a scheduled task named `JeoBts`
- You do not need administrator rights. The task starts when you log in, and Windows starts it again after a failure.
- A window named "JeoBts host" is open while it runs. Minimize it; closing it stops JeoBts.
- `jbs service stop` ends JeoBts at once and does not wait for running tasks. Check **Tasks & Queue** first.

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

## 2. Make it reachable

JeoBts listens only on `127.0.0.1`, so no other device can reach it directly. A tunnel on the same computer takes requests from your devices and passes them on. You need two things:

- **HTTPS.** JeoBts does not do it itself; the tunnel does. Browsers install the page as an app only over HTTPS.
- **The public address in JeoBts.** Without it, JeoBts refuses requests from the tunnel with `public_address_not_saved` or `invalid_host`. Only the signed Slack and Discord webhooks work without it.

We recommend a private tunnel, where only your own devices can open the address.

### With Tailscale

1. Install [Tailscale](https://tailscale.com/download) on the computer that runs JeoBts and on each device. Sign in to the same account everywhere.
2. On the computer that runs JeoBts, run this once. Use your own port if you changed it:

   ```bash
   tailscale serve --bg 4789
   ```

   If Tailscale asks you to turn on HTTPS, open the link it shows and agree. It then prints an address such as `https://my-mac.example.ts.net`. `tailscale serve status` shows it again.
3. On the same computer, open JeoBts at `http://127.0.0.1:4789` and go to **Providers & JEV** (key `5`). Scroll down to **Devices & hosting**.
4. Under **1. Public address**, enter the host name, for example `my-mac.example.ts.net`, and choose **Save**.

The label next to the title changes to "Address set". It works at once, without a restart.

Do not use `tailscale funnel` for this. It makes the address open to everybody on the internet.

### With another tunnel or a reverse proxy

Any tunnel works that offers HTTPS and forwards to `http://127.0.0.1:4789`. Save its host name in the same place. The address must look like `https://bots.example.com` or `https://bots.example.com:8443`. Not accepted are `http://`, a path, an IP address, `localhost` and wildcards.

A reverse proxy of your own must set `X-Forwarded-For` on every request, also when it passes on the host name. Without this header, anybody can send the local host name instead. JeoBts then takes the request for one from this computer, and everything answers that is meant for the local address only. nginx does not set the header by itself, so add these lines:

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

To check the setup, run both commands on another device. If you changed the port of JeoBts, change it in the second command too:

```bash
curl https://<your address>/v1/models
curl -H 'Host: 127.0.0.1:4789' https://<your address>/v1/models
```

Both answers must contain `public_origin_forbidden`. The second command does what an attacker would do: it gives the local host name, so only `X-Forwarded-For` still shows that the request comes from outside. An error page of the tunnel or proxy itself is fine too, because then the request did not reach JeoBts. If you see `invalid_api_key` or a list of models, stop the tunnel until the header arrives.

**What JeoBts cannot notice.** It knows a request from outside by the public host name or by one of these headers: `X-Forwarded-For`, `X-Forwarded-Host`, `X-Forwarded-Proto`, `X-Real-IP`, `Forwarded`, `Via`, `CF-Connecting-IP`. A proxy that adds none of them and sends a local host name looks exactly like a program on this computer. Plain port forwarding adds nothing either, so use it only for yourself. Keep your proxy up to date: with Apache before 2.4.54, for example, a caller can have `X-Forwarded-For` removed on the way.

If anybody on the internet can open the address, the sign-in is the only thing that protects JeoBts. Put a login of the tunnel provider in front of it, if there is one.

### Without the service

If you start JeoBts yourself, you can pass the address instead of saving it:

```bash
jbs ui --public-origin https://my-mac.example.ts.net
```

The option wins over the saved address. `jbs serve --ui` knows it too, but `serve` does not run tasks. The background service has no such option, so save the address in the Web UI.

### A computer without a screen

Pairing codes and settings are only available on the local address. To open it from another computer, forward the port with SSH. Use the same port number on both sides:

```bash
ssh -L 4789:127.0.0.1:4789 you@server
```

Keep that terminal open and go to `http://127.0.0.1:4789` in your browser. Sign in with the token from `~/.jeo-bot/daemon.token` on the server.

### What the public address shows

Only the Web UI, a health check (`/healthz`) and the signed Slack and Discord webhooks answer on the public address. `/rpc` and the model proxy (`/v1/models`, `/v1/chat/completions`, `/v1/messages`) refuse every request there, also with a valid key. The same is true for every request that comes through a tunnel or proxy, whether a public address is saved or not.

## 3. Pair a device

A pairing code connects one device, so you never have to type the access token on a phone. You create codes in the Web UI; there is no command for it.

1. On the computer that runs JeoBts, open `http://127.0.0.1:4789`, then **Providers & JEV** and **Devices & hosting**.
2. Under **2. Pair a device**, choose **Create pairing code**. You see a code like `ABCDE-FGHJK`, a QR code and the time that is left.
3. On the new device, open the public address. The page asks for the code. Follow the part for your device below.
4. The new device appears under **Your devices**.

A code works once and for 5 minutes. Capital letters, spaces and the dash do not matter. The QR code appears only after you have saved a public address.

### iPhone and iPad

Install first, then create the code and pair. Safari and the app on the home screen do not share the sign-in.

1. Open the public address in **Safari**.
2. Tap **Share**, then **Add to Home Screen**.
3. Open **JeoBts** from the home screen.
4. Enter the pairing code and a name, and tap **Connect**.

### Android

1. Scan the QR code, or open the public address in **Chrome**.
2. The code is already filled in if you scanned it. Tap **Connect**.
3. Open the Chrome menu and choose **Install app** or **Add to Home screen**.

### Another computer

1. Open the public address in the browser.
2. Enter the pairing code and a name, and choose **Connect**.

## 4. Install the page as an app

You can use the page in a normal browser tab. Installed, it has its own icon and window.

| Device | How to install |
|---|---|
| iPhone, iPad | Safari: Share > Add to Home Screen |
| Android | Chrome: menu > Install app, or Add to Home screen |
| Mac | Safari: File > Add to Dock. Chrome or Edge: install icon in the address bar |
| Windows | Edge or Chrome: install icon in the address bar |
| Linux | Chrome, Edge or Chromium: install icon in the address bar |

If the browser offers it, **Devices & hosting** also shows the button **Install on this device**.

The same works on the computer that runs JeoBts, with `http://127.0.0.1:4789`.

After an update of JeoBts, the app shows "JeoBts was updated. Reload to use the new version." Reload once.

## What a paired device may do

A paired device can use your bots. It cannot change how JeoBts is set up.

| | Paired device | Computer that runs JeoBts |
|---|---|---|
| Read chats, tasks, results and settings | Yes | Yes |
| Chat, send tasks, use rooms | Yes | Yes |
| Confirm or cancel tasks, **including changes to files** | Yes | Yes |
| Start the Coding Agent | Yes | Yes |
| Start team work, approve or cancel a plan, answer questions about it | Yes | Yes |
| Create a session or room, change a session, clear a chat | Yes | Yes |
| Delete a session or room | No | Yes |
| Create, edit, pause or remove bots | No | Yes |
| Change the team and its members | No | Yes |
| Providers, API keys, accounts, router, JEV mode | No | Yes |
| Post to a Discord or Slack channel, or fetch its new messages | No | Yes |
| Add, change, test or start Discord and Slack channels | No | Yes |
| Approve or restore skills, roll back the ontology | No | Yes |
| Public address, pairing codes, background work | No | Yes |
| Remove a device | Only itself | Every device |

If you try something else, the device shows "This change needs the computer that runs JeoBts."

- A device can only choose folders that you already gave to that bot. This is also true for sessions.
- The page never shows stored API keys, on any device.
- A device sees your folders in a short form, for example `~/notes` or `.../project`, because a full path contains the name of your account. E-mail addresses in texts are hidden there too, except when you confirm a message from Slack or Discord: that one is shown as it came.
- Signing in with the access token on the public address gives the same limited rights as a paired device.

## Manage your devices

Open **Devices & hosting** on the computer that runs JeoBts. **Your devices** lists each device with its last use and the date until which it stays signed in.

- **Remove a device:** choose **Remove**, then **Remove for good**. It is signed out at once, also if the app is open. Do this first when you lose a phone.
- **How long a device stays signed in:** 30 days from pairing. After that, pair it again. **Days a new device stays signed in** accepts 1 to 90 and counts for devices that you pair later.
- **Sign out on the device** removes it from the list too. To use it again, pair it again.
- **A restart of JeoBts** does not sign out paired devices.
- **Without a public address nobody gets in from outside.** If you clear it, paired devices stop working at once. They stay in the list and work again when you save the same address again, so remove the ones that you do not want back. If you change the address, stop the old tunnel too: depending on the tunnel, a paired device could otherwise still read through it.
- **A new access token does not lock out a device.** If you replace `~/.jeo-bot/daemon.token` and restart JeoBts, paired devices can still read everything. They only have to pair again before they can change something. To shut out a device, always use **Remove**.

The browser on the computer itself, where you signed in with the token, stays signed in for 24 hours or until JeoBts restarts.

## Schedules and channels in the background

Both switches are under **Background work** and are off at first:

- **Run scheduled jobs while JeoBts is open**: runs jobs that you added with `jbs schedule add`. JeoBts looks for due jobs about every 20 seconds. Read the last answer of a job with `jbs schedule show <id>`; `jbs schedule list` shows the ids. A scheduled job can never confirm anything for you. Work that needs your OK waits in **Tasks & Queue**.
- **Listen to the same channels again after a restart**: channels that you started on the **Discord & Slack** page start again by themselves. Put their variables into [`service.env`](#variables-for-the-service). More in [CHANNELS.md](./CHANNELS.md).

They work with the service and with `jbs ui`, but not with `jbs ui --dry-run`, `jbs ui --no-executor` or `jbs serve`.

## Safety advice

- A paired device can read all your chats and approve changes to files. Pair only devices that are yours and that have a screen lock.
- Prefer a private tunnel. Do not open the port in your router, and do not use `--allow-non-loopback` for this.
- Never send the access token or `daemon.token` to anybody. Use a pairing code for a new device, and create it only when you are about to use it.
- If another app needs models from `jbs serve`, give it the key from `jbs proxy-key`, not the access token. `jbs proxy-key rotate` replaces that key.
- Remove devices that you no longer use.

## Problems and what to do

| What you see | What to do |
|---|---|
| `port 4789 is already in use` | Stop the `jbs ui` that is still open, or install with `--port 4800`. |
| `the service does not answer on port 4789 yet` | Wait a moment and run `jbs service status`. Then read `jbs service logs`. |
| `the JeoBts service is not installed` | Run `jbs service install`. |
| `service.env can be read by other users` in the log | Run `chmod 600 ~/.jeo-bot/service.env`, then `jbs service start`. |
| The service still runs the old version | Run `jbs service install` again. |
| `public_address_not_saved` in the browser | The request came through a tunnel or proxy, but no public address is saved. Save it on the computer that runs JeoBts, see [Make it reachable](#2-make-it-reachable). |
| `invalid_host` in the browser | The public address in JeoBts is missing or differs from the address of the tunnel. Save the host name exactly as the tunnel shows it. |
| The public address does not open at all | Check that the computer is awake, that `jbs service status` says "answering", and that the tunnel runs (`tailscale serve status`). On the phone, check that Tailscale is connected. |
| "This code is wrong, used or expired." | Create a new code. A restart of JeoBts also makes old codes invalid. |
| "Too many attempts." | Wait a minute. JeoBts allows 10 attempts per minute for all devices together. |
| The iPhone app asks for a code although Safari is connected | This is normal. Enter a new code in the app. |
| There is no install icon | Use the HTTPS address, not `http://` with an IP address. Some browsers cannot install pages. Use Safari, Chrome or Edge, or stay in a normal tab. |
| "This change needs the computer that runs JeoBts" | Make this change at `http://127.0.0.1:4789` on that computer. |
| Channels or schedules stopped after a restart | Turn on the switches under **Background work**, and check `service.env`. |

## Remove everything

```bash
jbs service uninstall
tailscale serve reset
```

The second command removes all addresses that `tailscale serve` offers on this computer. Then clear the public address under **Devices & hosting**, remove your devices there, and delete the app from the home screen like any other app. Your bots stay in `~/.jeo-bot`.
