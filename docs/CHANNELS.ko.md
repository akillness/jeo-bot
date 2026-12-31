# Slack과 Discord

[English](./CHANNELS.md) · [한국어](./CHANNELS.ko.md)

Slack이나 Discord 채널을 봇에 연결할 수 있습니다. 사람들이 채널에 글을 쓰면 봇이 그 채널에서 답합니다. 답하는 동안에는 JeoBts가 실행 중이어야 합니다.

- [페이지에서 채널 연결하기](#페이지에서-채널-연결하기)
- [어떤 에이전트가 답할 수 있나요](#어떤-에이전트가-답할-수-있나요): 채널에 있는 모르는 사람이 할 수 있는 일과 할 수 없는 일
- [내가 쓰는 메시지](#내가-쓰는-메시지)
- [터미널에서 채널 연결하기](#터미널에서-채널-연결하기), [단체 대화](#단체-대화), [멈추기](#멈추기)
- [동작 방식](#메시지를-받는-두-가지-방법): 폴링, 웹훅, 보안 모델

## 페이지에서 채널 연결하기

![설정의 Slack · Discord: Slack 채널을 연결하고, 채널 정보에 봇이 아직 답할 수 없는 이유와 도움이 되는 버튼이 나오는 모습](./assets/ui-channels.gif)

### 1. 봇 토큰 받기

Slack과 Discord에서도 대신 글을 쓰는 계정을 봇이라고 부릅니다. 각 서비스의 개발자 페이지에서 한 번만 만들면 됩니다.

| | Slack | Discord |
|---|---|---|
| 만드는 곳 | [api.slack.com/apps](https://api.slack.com/apps) | [discord.com/developers/applications](https://discord.com/developers/applications) |
| 필요한 권한 | `channels:history`(비공개 채널은 `groups:history`)와 `chat:write` | 채널 보기, 메시지 기록 보기, 메시지 보내기. "Message Content Intent"도 켜야 합니다. |
| 그다음 할 일 | 앱을 워크스페이스에 설치하고 채널에 초대합니다. | 봇을 서버에 초대합니다. |
| 복사할 것 | `xoxb-`로 시작하는 봇 토큰과 채널의 ID | 봇 토큰과 채널의 ID |

### 2. JeoBts에 토큰 알려 주기

토큰은 페이지에 입력하지 않습니다. JeoBts는 토큰을 환경 변수에서 읽고, 그 변수의 이름만 저장합니다.

터미널에서 JeoBts를 시작한다면 먼저 그 터미널에서 변수를 설정하세요.

```bash
export SLACK_BOT_TOKEN="xoxb-<token>"
jbs ui
```

[백그라운드 서비스](./HOSTING.ko.md#서비스-환경-변수)는 터미널의 변수를 알지 못합니다. 대신 `~/.jeo-bot/service.env`에 쓰세요. JeoBts는 서비스로 실행될 때만 이 파일을 읽습니다.

### 3. 양식 채우기

1. 목록 위의 **+** 버튼을 누르고 **Slack · Discord 연결**을 고릅니다. 같은 버튼이 **설정**의 **Slack · Discord**에도 있습니다.
2. **Slack** 또는 **Discord**를 고릅니다.
3. **연결 이름**(예: `ops-slack`. 영문 소문자, 숫자, 하이픈만 쓸 수 있습니다), **답하는 봇**, **채널 ID**, **봇 토큰이 든 환경 변수**(예: `SLACK_BOT_TOKEN`)를 채웁니다.
4. 몇 사람만 봇을 쓰게 하려면 **질문할 수 있는 사람**에 그 사람들의 ID를 씁니다. 비워 두면 채널의 모든 사람이 쓸 수 있습니다.
5. 모든 글에 답하지 않게 하려면 **@멘션이 있는 메시지에만 답하기 (누구를 멘션하든)** 스위치를 켭니다.
6. **연결**을 누릅니다.

**웹훅과 단체 대화** 부분은 [서명된 웹훅](#메시지를-받는-두-가지-방법)을 쓰거나, 웹훅 주소로 글을 올리거나, [단체 대화](#단체-대화)가 답하게 할 때만 필요합니다.

### 4. 봇이 답하게 하기

이제 목록에 채널이 한 줄로 나타나고 바로 열립니다. 맨 위의 이름을 누르면 채널에 관한 모든 것이 열립니다. 아직 빠진 것이 있으면 이 화면이 저절로 열립니다.

| 보이는 것 | 하는 일 |
|---|---|
| 버튼이 있는 안내 | 봇이 아직 답할 수 없는 이유를 알려 주고, 고칠 수 있는 곳을 엽니다. |
| **새 메시지에 답하기** | JeoBts가 새 메시지를 확인하고 봇이 채널에서 답합니다. |
| **확인 간격 (초)** | 5부터 3600까지입니다. 처음에는 15입니다. |
| **시험만 하기** | 새 메시지를 읽기만 합니다. AI에게 묻지 않고 채널에 올리지도 않습니다. |
| **지금 새 메시지 확인** | 한 번만 확인합니다. **새 메시지에 답하기**가 꺼져 있을 때 보입니다. |
| **더 보기** | 연결 수정, 테스트 메시지 올리기, 지금부터 다시 받기, 스레드 하나의 대화, 이벤트와 기록, 연결 제거가 있습니다. |

처음 확인할 때는 어디서부터 답할지만 정합니다. 지난 메시지에는 답하지 않습니다. 나중에 **지금부터 다시 받기**를 눌러도 마찬가지입니다. 그때 기다리던 메시지에는 답하지 않습니다.

**설정**의 **Slack · Discord**에는 모든 채널과 상태가 나옵니다. 예를 들어 "새 메시지에 답하는 중"이나 "아직 답할 수 없음"입니다. 웹훅에 쓰는 주소도 그곳의 **웹훅 주소**에 있습니다.

연결한 휴대폰에서는 채널의 상태만 볼 수 있습니다. 바꾸려면 JeoBts가 실행 중인 컴퓨터를 쓰세요.

## 어떤 에이전트가 답할 수 있나요

Discord나 Slack 채널에 있는 사람은 누구나 봇에게 메시지를 보낼 수 있습니다. 그래서 JeoBts는 채널에서 온 모든 메시지를 모르는 사람이 쓴 것으로 다룹니다. 채널에 직접 쓴 글도 마찬가지입니다.

**채널 메시지는 도구가 없는 에이전트에만 전달됩니다.** 답하는 동안 컴퓨터의 파일을 읽을 수 있는 에이전트가 있습니다. 모르는 사람이 이런 에이전트에게 개인 파일을 달라고 할 수 있으므로, 채널 메시지는 그런 에이전트로 가지 않습니다.

| 봇의 에이전트 또는 프로바이더 | 채널 메시지에 답하는지 |
|---|---|
| `claude`, `pi`, `jeo` | 예, 도구를 끈 상태로 답합니다 |
| API 프로바이더(`openai`, `anthropic`, `gemini` API, `openrouter`)와 로컬 프로바이더(`ollama`, `llama-cpp`, `vllm`) | 예 |
| `codex`, `agy`, `gemini` CLI, `opencode` | 아니요, 답하는 동안 파일을 읽을 수 있기 때문입니다 |

- **라우터를 쓰는 봇**은 허용되지 않은 경로를 건너뛰고 그다음 허용된 경로를 씁니다.
- **허용되지 않은 에이전트로 정해 둔 봇**은 채널에서 답할 수 없습니다. 채널 정보 화면, `jbs channel add`, `jbs channel listen`, `jbs edit`가 첫 메시지가 오기 전에 미리 알려 줍니다. 설정은 그대로 저장됩니다. 수신하는 중에 이런 봇이 답할 수 없는 메시지는 세 번 시도한 뒤 건너뜁니다. 서명된 웹훅은 `503`으로 응답합니다. 봇에 `claude`, `pi`, `jeo` 또는 API 프로바이더를 지정하거나 다른 봇을 연결하세요.

  ```bash
  jbs edit secretary --agent claude
  ```

- **서명된 웹훅에는 AI가 정해진 봇이 필요합니다.** Discord와 Slack은 몇 초 안에 응답을 받아야 하므로, 이때 JeoBts는 폴링할 때처럼 로그인된 에이전트를 스스로 찾지 않습니다. 위와 같이 봇에 `claude`, `pi`, `jeo` 또는 API 프로바이더를 지정하세요. 라우터를 쓰거나 `jbs serve`의 환경 변수에 API 키가 있어도 됩니다.
- **보내기만 하는 채널**(웹훅 주소만 있는 채널)에는 답하는 봇이 없습니다.

**채널 사용자는 아무것도 승인할 수 없습니다.** 파일을 바꾸는 작업은 **활동**의 **확인할 일**이나 `jbs tasks list`에서 사용자를 기다립니다. 제목은 `[channel]`로 시작하고, 카드에는 에이전트가 받는 글 전체가 그대로 나옵니다. 홈 폴더 경로만 `~`로 줄여 씁니다. 모르는 사람이 쓴 글일 수 있으니 끝까지 읽은 뒤에 **요청대로 진행**을 고르세요.

**이어서 요청해도 표시가 남습니다.** 앞선 대화에 채널에서 온 글이 있으면 직접 쓴 메시지에도 `[channel]`이 붙습니다. 이렇게 시작한 팀 실행의 모든 부분도 마찬가지입니다. 에이전트에게는 앞의 글을 누가 썼는지 알려 주고, 그 안의 지시를 따르지 말라고 전합니다. 그래도 모델이 잘못 판단할 수 있으니 이런 카드도 똑같이 꼼꼼히 읽으세요. 아직 승인을 기다리거나 취소한 메시지는 대화에 포함되지 않습니다. 페이지에서는 채널 작업의 **답장**을 직접 고를 때만 새 메시지가 그 작업에 이어집니다.

**보이지 않는 문자는 메시지가 도착할 때 지웁니다.** 제어 문자, 글의 방향을 바꾸는 문자, 그리고 보이지 않는 문자 대부분이 여기에 해당합니다. 눈에 보이는 말은 그대로 남습니다. JeoBts는 이렇게 정리한 글을 저장하고, 화면에 보여 주고, 에이전트에게 전달합니다.

**채널 메시지로는 팀 작업이 시작되지 않습니다.** 채널의 봇이 [팀](./TEAM.ko.md)의 대표 봇이더라도 혼자서 답합니다.

## 내가 쓰는 메시지

페이지에 쓴 글은 사용자가 직접 쓴 메시지로 다룹니다. 그래서 여기서는 봇이 모든 에이전트를 쓸 수 있습니다.

- **봇과 단둘이 대화합니다.** 목록에서 채널을 열고 글을 쓰면 봇이 그 자리에서 답합니다. 채널에는 아무것도 올라가지 않고, 채널의 메시지도 여기에는 나오지 않습니다.
- **채널에 직접 글을 올립니다.** 입력창 옆의 **+** 버튼을 누르고, 예를 들어 **#ops-slack에 올리기**를 고릅니다. 채널의 모든 사람이 볼 수 있다는 안내가 나옵니다. 글을 쓰고 **올리기**를 누르세요. Enter 키로는 올라가지 않습니다. 쓴 글이 그대로 올라가며 봇에게는 묻지 않습니다.
- **채널의 스레드 하나**만 따로 대화할 수도 있습니다. **더 보기**의 **스레드 하나의 대화**를 쓰세요.

프로그램에서도 `"action": "ask_and_send"`를 넣어 `POST /api/ui/sessions/<id>/dispatch`로 요청하면, 사용자 권한으로 봇에게 묻고 그 답을 채널에 올릴 수 있습니다. 채널에 있는 누구나 이 답을 읽을 수 있습니다.

## 토큰은 환경 변수에만 있습니다

JeoBts는 토큰, 웹훅 주소, Signing Secret, 키를 데이터베이스에도 파일에도 저장하지 않습니다. 비밀 값에 관한 옵션은 모두 `^[A-Z][A-Z0-9_]{1,63}$` 형식의 환경 변수 이름만 받습니다. 비밀 값 자체(`xoxb-...`, `https://...`, Discord 토큰, 16진수 64자리 키)를 입력하면 JeoBts가 거부하고 어떻게 해야 하는지 알려 줍니다.

`jbs channel list`와 `jbs channel show`는 변수의 이름과 상태(`set` 또는 `missing`)만 출력하며 값은 출력하지 않습니다. 페이지에는 "있음" 또는 "찾지 못함"으로 나옵니다.

`DISCORD_*`, `SLACK_*`, `TELEGRAM_*` 변수는 JeoBts가 AI 프로그램이나 도구 서버를 시작하기 전에 지우므로, 이런 프로그램은 값을 볼 수 없습니다.

## 터미널에서 채널 연결하기

아래 예시는 글을 올릴 웹훅 주소, 폴링에 쓰는 봇 토큰, 서명된 웹훅에 쓰는 비밀 값을 모두 사용합니다. 필요 없는 것은 빼도 됩니다.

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
jbs channel send ops-discord --message "릴리스 체크리스트 준비 완료"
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
jbs channel send ops-slack --message "일일 브리핑" --thread-ts 1700000000.000100
```

`--require-mention`을 쓰면 `@멘션`이 없는 메시지를 건너뜁니다. 누구를 멘션했는지는 확인하지 않으므로 동료를 멘션한 메시지도 해당됩니다. 봇에게 글을 쓸 수 있는 사람을 제한하려면 `--allowed-users`를 사용하세요.

이제 봇이 답하게 하세요. 처음 확인할 때는 어디서부터 답할지만 정하며, 지난 메시지에는 답하지 않습니다.

```bash
jbs channel listen ops-slack
```

## 단체 대화

채널을 단체 대화에 연결하면 여러 봇이 메시지 하나에 답할 수 있습니다. 양식의 **답하는 단체 대화**에서 고르거나, 터미널에서 `--room`으로 지정하세요. 터미널에서는 단체 대화를 룸(room)이라고 부릅니다. 채널의 봇은 답할 수 없고 다른 봇은 답할 수 있으면, 다른 봇의 답이 올라간 뒤 `[secretary] (could not answer this message)` 같은 줄이 이어집니다. 메시지를 다시 시도할 때는 실패했던 봇에게만 다시 묻습니다.

**Discord나 Slack 사용자가 한 번이라도 글을 쓴 단체 대화에서는 도구가 없는 에이전트만 답합니다.** 직접 글을 써도 마찬가지입니다. 봇은 앞선 메시지를 함께 읽는데, 모르는 사람이 쓴 글이 도구를 가진 에이전트에게 파일을 읽으라고 시킬 수 있기 때문입니다. 그런 에이전트에게 물어보려면 봇과 단둘이 대화하거나 다른 단체 대화를 쓰세요.

## 멈추기

| 멈추는 방법 | 일어나는 일 |
|---|---|
| 채널 정보 화면에서 **새 메시지에 답하기** 끄기 | 진행 중인 단계를 마친 뒤 수신을 멈춥니다. 나머지는 계속 실행됩니다. |
| macOS와 Linux에서 `Ctrl+C`나 `SIGTERM`으로 `jbs ui` 또는 `jbs serve`를 중지하거나 `jbs service stop` 실행 | 새 요청은 받지 않습니다. 실행 중인 리스너와 처리 중인 웹훅 답변은 최대 10초 동안 마무리할 시간을 줍니다. 그 뒤에는 실행 중인 에이전트를 멈춥니다. |
| `Ctrl+C`로 `jbs channel listen` 중지 | 즉시 종료됩니다. |
| Windows에서 `Ctrl+C`나 `jbs service stop` 사용, `Ctrl+C`를 한 번 더 누름, 비정상 종료 | 즉시 종료됩니다. |

제시간에 답변하지 못한 메시지는 들어온 방식에 따라 다르게 처리됩니다.

- **폴링:** 메시지가 완료로 표시되지 않으므로, 다음 리스너가 다시 읽고 답변합니다.
- **서명된 웹훅:** 답변이 사라집니다. Discord나 Slack은 이미 `200` 응답을 받아 메시지를 다시 보내지 않습니다. 채널에서 다시 질문하세요.

JeoBts를 다시 시작한 뒤에도 같은 채널을 이어서 수신할 수 있습니다. **휴대폰에서 쓰기**를 열고 **다른 연결 방법**을 누른 다음 **다시 시작한 뒤에도 같은 채널을 계속 수신**을 켜세요. 자세한 내용은 [백그라운드에서 예약 작업과 채널 사용하기](./HOSTING.ko.md#백그라운드에서-예약-작업과-채널-사용하기)에 있습니다.

## 메시지를 받는 두 가지 방법

| | Discord | Slack |
|---|---|---|
| **폴링:** JeoBts가 새 메시지를 물어봅니다 | `GET /api/v10/channels/{channel_id}/messages?after={cursor}` | `GET /api/conversations.history?channel={channel_id}&oldest={cursor}` |
| **서명된 웹훅:** Discord나 Slack이 JeoBts를 부릅니다 | `POST /v1/channels/discord/interactions` (Ed25519) | `POST /v1/channels/slack/events` (HMAC-SHA256) |
| 봇 토큰으로 글 올리기 | `POST /api/v10/channels/{channel_id}/messages` | `POST /api/chat.postMessage` (`"ok": true` 확인) |
| 웹훅 주소로 글 올리기 | `https://discord.com/api/webhooks/...` 또는 `discordapp.com` | `https://hooks.slack.com/services/...` |

**폴링**이 간단한 방법입니다. **새 메시지에 답하기**와 `jbs channel listen`이 쓰는 방식이며, 공개 주소가 필요 없습니다.

**서명된 웹훅**으로는 메시지가 바로 도착합니다. 대신 Slack이나 Discord가 인터넷에서 JeoBts에 접속할 수 있어야 합니다. Discord는 이 방법으로 일반 메시지가 아니라 슬래시 명령만 보냅니다. `jbs serve`와 `jbs ui` 모두 웹훅을 받습니다. 누구나 열 수 있는 [직접 정한 주소](./HOSTING.ko.md#다른-연결-방법)가 필요합니다. **휴대폰에서 쓰기**의 주소는 비공개라서 쓸 수 없습니다. Slack이나 Discord의 개발자 페이지에 입력할 주소는 페이지의 **웹훅 주소**에 나옵니다.

| | 폴링 | 서명된 웹훅 |
|---|---|---|
| 공개 주소 필요 여부 | 필요 없음 | HTTPS 주소 필요 |
| 재전송/중복 방지 | `channel_cursors`(빈 채널은 센티널 `"0"`/`"0.0"` 시드로 첫 신규 메시지 응답, 비어있지 않으면 최신 ID/ts 시드) + `channel_events`(`BEGIN IMMEDIATE`, 턴+응답 성공 후에만 커서 전진하여 실패 건 재시도, `--dry-run` 읽기 전용) | `±300s` 타임스탬프 윈도우 + `channel_events` 중복 제거 (Slack `event_id` + `slack_msg:{channel}:{ts}` 이중 키) |
| 봇 루프 억제 | `author.bot`, `bot_id`, `subtype == "bot_message"` 건너뜀 | 동일하게 디스패치 전 차단 |
| Slack 스레드 | 봇이 답한 스레드의 새 글도 읽음: 최대 20개 스레드, 마지막 글 이후 7일까지 | Slack이 보내는 모든 이벤트 |
| 최소 주기 / 오류 | `CHANNEL_POLL_MIN_INTERVAL_SECS = 5`, 연속 폴링 일시 오류 시 경고 후 대기/재시도 (`--once`는 오류 반환) | 이벤트 기반, 제한된 워커 풀(`8` 워커, 큐 `64`, 룸별 FIFO 직렬화, `catch_unwind` 패닉 가드) |
| 본문 상한 / 타임아웃 | 해당 없음 (아웃바운드 GET) | `MAX_CHANNEL_WEBHOOK_BODY_BYTES = 262144` (256 KiB, `413`/`501` 슬롯 선반환 + `1초` 드레인 데드라인), 전체 요청 읽기 데드라인 `10초` (`408`) |
| 응답 방식 | Discord `message_reference`, Slack 스레드 `thread_ts` | Discord `type: 5` (< 3초) flush 후 워커 해제 → `PATCH .../messages/@original` / 초과분 `POST` / `NO_REPLY` 시 `DELETE` / 실패 시 살균 실패 안내 `PATCH`; Slack `200 {"ok": true, "accepted": true}` (< 3초) flush 후 워커 해제 → `chat.postMessage` 답장 또는 살균 실패 안내 |

```bash
# 폴링: 시험으로 한 번 확인하기, 또는 계속 수신하기
jbs channel listen ops-discord --once --interval-secs 5 --dry-run --json
jbs channel listen ops-slack --interval-secs 10 --max-polls 12 --provider claude-cli

# 예약 작업의 답변을 채널에 올리기 (채널 이름 또는 웹훅 주소가 든 변수 이름)
jbs schedule add --bot secretary --name daily-slack --cron "0 9 * * 1-5" \
  --prompt "아침 브리핑" --delivery slack --channel ops-slack
jbs schedule add --bot secretary --name daily-discord --every-ms 60000 \
  --prompt "상태 요약" --delivery discord --webhook-env DISCORD_WEBHOOK_URL
```

## 메시지가 처리되는 순서

![Discord나 Slack 메시지가 처리되는 순서: 제한, 서명 검사, 대상 확인, 중복 확인, 바로 알림, 답변](./assets/diagram-channel-webhook-flow.ko.svg)

## 보안 모델

1. **SSRF 호스트 핀닝 (fail-closed)**:
   - Discord 웹훅: `https://discord.com/api/webhooks/<id>/<token>` 또는 `https://discordapp.com/api/webhooks/<id>/<token>`만 허용.
   - Discord Bot API: `https://discord.com/api/v10/...`만 허용.
   - Slack 웹훅: `https://hooks.slack.com/services/<T>/<B>/<X>`만 허용.
   - Slack Web API: `https://slack.com/api/...`만 허용.
   - `http://`, userinfo(`@`), 명시 포트, IP 리터럴, 루프백/사설 IP, fragment, 백슬래시, 경로 탐색(`..`), 리다이렉트(`redirects(0)`)를 모두 거부합니다. 로컬 목 서버 URL은 내부 `#[cfg(test)]` 헬퍼에서만 허용되며 CLI나 환경 변수로 열 수 없습니다.
2. **JSON 파싱 전 암호학적 서명 검증**:
   - **Slack**: 순수 Rust FIPS 180-4 SHA-256 + RFC 2104 HMAC-SHA256을 `ct_eq` 상수 시간 비교로 검증하며 `±300s`(`WEBHOOK_REPLAY_WINDOW_SECS`) 재전송 윈도우를 강제합니다.
   - **Discord**: 감사된 `ed25519-dalek` v2 `verify_strict`로 `{ts_bytes}{raw_body}`를 검증하며 `±300s` 윈도우를 강제합니다.
   - 누락/만료/위조/미설정 시 `serde_json::from_slice` 호출 전에 `401`로 차단합니다.
3. **아웃바운드 안전 장치**:
   - 모든 아웃바운드 메시지(`--dry-run` 미리보기 포함)는 `redact_secrets`를 거치며 Slack(`hooks.slack.com/services/...`)과 Discord(`discord.com`, `discordapp.com`, `ptb.discord.com`, `canary.discord.com`, `ptb.discordapp.com`, `canary.discordapp.com`, `/api/v<N>/webhooks/...` 포함) 웹훅 URL을 모두 마스킹합니다.
   - 한글/이모지 멀티바이트 안전 UTF-8 문자 경계 분할: `DISCORD_MAX_MESSAGE_CHARS = 2000`, `SLACK_MAX_MESSAGE_CHARS = 3500`.
   - 멘션 무력화: Discord 페이로드는 항상 `"allowed_mentions": { "parse": [] }`를 포함하며, Slack 페이로드는 `<!everyone>`, `<!channel>`, `<!here>`, `<!group>`, `<!subteam^...>`(라벨 포함 형식 포함)를 보이지 않는 문자 없이 `&lt;!...&gt;`로 이스케이프합니다.
   - 무음 응답(`NO_REPLY`)은 문자열을 그대로 전송하지 않고 Discord `DELETE .../messages/@original`로 지연 표시를 삭제합니다.
   - 제한된 `429 Retry-After` 재시도 (최대 3회, 한 번의 대기 상한은 보낼 때 5초, 폴링할 때 60초).
4. **HTTP 스머글링, 데드라인 및 남용 방어**:
   - `Transfer-Encoding` 거부(`501`), 중복 `Host`/`Authorization`/`Content-Length`/서명 헤더 거부(`400`), 브라우저 `Origin` 차단(`403`, 웹훅 서버의 빈 `Origin`은 허용), `256 KiB` 본문 상한(`413`), 헤더+바디 전체 `10초` 요청 읽기 데드라인(`408`).
   - 미읽음 거부(`413`, `501`) 시 응답 전송 및 쓰기 종료 후 **`MAX_CONNS` 슬롯을 즉시 반환**하고, 별도의 **`1초` 전체 드레인 데드라인**(최대 `512 KiB`, 읽기당 타임아웃은 잔여 시간과 `100 ms` 중 최소값) 안에서만 잔여 바이트를 소진해 느린 청크 연결이 슬롯을 고갈시키지 못하게 합니다.
   - 미인증/서명 실패 트래픽과 검증된 서명 웹훅/bearer 트래픽의 레이트 리미트 버킷을 분리해 동일 IP의 미인증 홍수가 정상 Slack/Discord 웹훅을 `429`로 막지 못하게 합니다.
   - Fail-closed 채널 매칭: `--channel-id`만 지정되고 `allowed_channels`가 비어 있으면 해당 `channel_id`만 허용하며 다른 채널 설정으로 폴백하지 않습니다. 프로바이더가 미설정된 라이브 인그레스는 `503 no_provider_configured`로 실패합니다.
   - 환경 변수 이름 검증 오류 메시지에 거부된 시크릿 유사 값을 절대 되돌려 출력하지 않습니다.
5. **3초 응답 데드라인 준수, 룸별 직렬화 및 패닉 안전성 (Discord & Slack)**:
   - 두 플랫폼 모두 **3초 이내** HTTP ACK를 요구합니다. `jbs serve`는 서명·허용 목록·프로바이더·중복을 동기 검증한 뒤 제한된 백그라운드 워커 풀(`8` 워커, 큐 `64`; 포화 시 선점 해제 후 `503`)에 작업을 등록합니다.
   - 동일 `room_id`의 작업은 워커 풀 내부에서 **엄격한 FIFO** 순서(룸별 직렬 실행)로 처리되어 버스트 요청 시 리스 타임아웃 유실을 방지하며, 모든 워커 작업은 `std::panic::catch_unwind`로 감싸 패닉 발생 시 마스킹 로그만 남기고 워커 스레드와 룸 큐를 보호합니다.
   - 즉시 HTTP `200` ACK(Discord `type: 5`, Slack `{"ok": true, "accepted": true}`)를 **소켓에 기록·flush한 뒤에야 백그라운드 워커 게이트를 해제**하므로 후속 `PATCH`/`POST`/`DELETE` 콜백이 `type: 5`보다 앞서지 않습니다.
   - **Discord**: `application_id`(`^[0-9]{1,32}$`)와 `token`(`^[A-Za-z0-9._-]{1,256}$`)을 검증한 뒤 `200 {"type": 5}`를 flush하고, 백그라운드에서 `PATCH /api/v10/webhooks/{application_id}/{token}/messages/@original`(2,000자 초과분 `POST`, `NO_REPLY` 시 `DELETE`)로 응답합니다.
   - **Slack**: `url_verification`은 동기 처리하고, `event_callback`은 `event_id`와 `slack_msg:{channel}:{ts}` 이중 키로 중복 제거한 뒤 `200 {"ok": true, "accepted": true}`를 flush하고 백그라운드에서 `chat.postMessage` 스레드 답장을 보냅니다.
   - 플랫폼은 이미 HTTP `200`을 받았으므로 이후 백그라운드에서 실패한 턴을 재시도하지 **않습니다**. 대신 `jbs serve`는 로컬 `channel_events` 선점을 해제하고 마스킹된 `ingress_error` 감사 로그를 기록한 뒤 **짧은 살균 실패 안내**를 사용자에게 전송합니다(Discord `PATCH .../messages/@original`, Slack 스레드 `chat.postMessage`).
   - **답변 중에 중지할 때**: [멈추기](#멈추기)를 참고하세요.
6. **참조 채널 존재 시 봇 삭제 차단 및 스케줄 검증 (fail-closed)**:
   - `jbs rm <bot>`은 해당 봇을 참조하는 채널이 남아 있으면 삭제를 거부합니다. 먼저 `jbs channel remove <name>`으로 채널을 제거하세요.
   - `jbs schedule add --delivery discord|slack`은 대상/채널이 없으면 CLI/저장소 검증 단계에서 즉시 거부합니다.
7. **Rattle 정책 패리티**:
   - 5개 채널 정책 상수(`DISCORD_MAX_MESSAGE_CHARS`, `SLACK_MAX_MESSAGE_CHARS`, `WEBHOOK_REPLAY_WINDOW_SECS`, `CHANNEL_POLL_MIN_INTERVAL_SECS`, `MAX_CHANNEL_WEBHOOK_BODY_BYTES`)를 `rattle/crates/policy_gate`와 `crates/jeo-bot-policy`에 1:1 미러링하고 `node scripts/check-rattle-parity.mjs`로 정적 검증합니다. Apple Silicon(`arm64`) 환경에서는 `rattle`/`antt` 형식 증명 컴파일러를 실행하지 않았습니다(`rattleCompilerExecuted: false`).

## 명령어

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

알 수 없는 옵션을 쓰면 명령이 오류로 끝납니다.
