# Discord 및 Slack 채널 연동

`JeoBts`는 `#![forbid(unsafe_code)]`, 경량 블로킹 의존성, 환경 변수 이름 전용 시크릿 정책을 유지하면서 **Discord** 및 **Slack** 채널의 아웃바운드 전송, 로컬 폴링 브리지, 스케줄러 전달, 서명 검증 HTTP 웹훅 인그레스(`jbs serve`)를 지원합니다.

[English](./CHANNELS.md) · [한국어](./CHANNELS.ko.md)

## 빠른 개요

| 모드 | Discord | Slack |
|---|---|---|
| 아웃바운드 웹훅 | `https://discord.com/api/webhooks/...` 또는 `discordapp.com` | `https://hooks.slack.com/services/...` |
| 아웃바운드 Bot / Web API | `POST /api/v10/channels/{channel_id}/messages` (`Authorization: Bot`) | `POST /api/chat.postMessage` (`Authorization: Bearer`, `"ok": true` 엄격 확인) |
| 로컬 폴링 (`channel listen`) | `GET /api/v10/channels/{channel_id}/messages?after={cursor}` | `GET /api/conversations.history?channel={channel_id}&oldest={cursor}` |
| 서명 검증 HTTP 인그레스 (`jbs serve`) | `POST /v1/channels/discord/interactions` (Ed25519) | `POST /v1/channels/slack/events` (HMAC-SHA256) |
| 스케줄러 전달 | `--delivery discord --channel <name>` 또는 `--webhook-env ENV` | `--delivery slack --channel <name>` 또는 `--webhook-env ENV` |

## 시크릿 모델: 환경 변수 이름만 저장

`JeoBts`는 평문 토큰, 웹훅 URL, 사이닝 시크릿, Ed25519 키를 SQLite나 JSON에 **절대 저장하지 않습니다**. 모든 시크릿 인자는 `^[A-Z][A-Z0-9_]{1,63}$` 패턴의 환경 변수 이름만 허용하며, `xoxb-...`, `https://...`, Discord 토큰, 64자 hex 키 같은 원시 값은 즉시 거부됩니다.

`channel list`와 `channel show`는 환경 변수 **이름**과 불리언 상태(`set` / `missing`)만 출력하며 실제 값은 절대 노출하지 않습니다.

`DISCORD_*`, `SLACK_*`, `TELEGRAM_*` 및 링커 인젝션 변수는 `build_bot_child_env`에서 모두 차단되어 LLM/MCP 자식 프로세스로 전달되지 않습니다.

[백그라운드 서비스](./HOSTING.ko.md#서비스-환경-변수)는 셸의 환경 변수를 인식하지 못합니다. 대신 `~/.jeo-bot/service.env`에 작성하세요. `JeoBts`는 서비스로 실행될 때만 이 파일을 읽습니다.

## 에이전트별 사용 권한

Discord나 Slack 채널에 있는 사람은 누구나 사용자의 봇에게 메시지를 보낼 수 있습니다. 그래서 `JeoBts`는 사용자가 직접 입력한 경우에도 채널에서 온 모든 메시지를 모르는 사람이 보낸 것으로 취급합니다.

**채널 메시지는 도구가 없는 에이전트에만 전달됩니다.** 일부 에이전트는 답변하는 동안 사용자 컴퓨터의 파일을 읽을 수 있습니다. 모르는 사람이 이런 에이전트에게 개인 파일을 요청할 수 있으므로, 채널 메시지는 해당 에이전트로 전달되지 않습니다.

| 봇의 에이전트 또는 프로바이더 | 채널 메시지 답변 여부 |
|---|---|
| `claude`, `pi`, `jeo` | 예, 도구를 끈 상태로 답변합니다 |
| API 프로바이더(`openai`, `anthropic`, `gemini` API, `openrouter`)와 로컬 프로바이더(`ollama`, `llama-cpp`, `vllm`) | 예 |
| `codex`, `agy`, `gemini` CLI, `opencode` | 아니요, 답변하는 동안 파일을 읽을 수 있기 때문입니다 |

- **라우터를 사용하는 봇**은 허용되지 않은 경로를 건너뛰고 다음으로 허용된 경로를 사용합니다.
- **허용되지 않은 에이전트로 설정된 봇**은 채널에 답변할 수 없습니다. `jbs channel add`, `jbs channel listen`, `jbs edit`와 Web UI의 채널 카드가 첫 메시지가 오기 전에 미리 알려 줍니다. 설정은 그대로 저장됩니다. 채널을 수신하는 중에 이런 봇이 답할 수 없는 메시지는 세 번 시도한 뒤 건너뜁니다. 서명된 웹훅은 `503`으로 응답합니다. 봇에 `claude`, `pi`, `jeo` 또는 API 프로바이더를 지정하거나 다른 봇을 연결하세요.

  ```bash
  jbs edit secretary --agent claude
  ```

- **서명된 웹훅에는 AI가 정해진 봇이 필요합니다.** Discord와 Slack은 몇 초 안에 응답을 받아야 하므로, 웹훅에서는 폴링할 때처럼 `JeoBts`가 로그인된 에이전트를 스스로 찾지 않습니다. 위와 같이 봇에 `claude`, `pi`, `jeo` 또는 API 프로바이더를 지정하세요. 라우터를 쓰거나 `jbs serve`의 환경 변수에 API 키가 있어도 됩니다.
- **보내기만 하는 채널**(웹훅 주소만 있는 채널)에서는 답하는 봇이 없으므로 알림이 나오지 않습니다.

**채널 사용자는 어떤 것도 승인할 수 없습니다.** 파일을 변경하는 작업은 **작업 · 확인함**이나 `jbs tasks list`에서 사용자의 승인을 기다립니다. 제목은 `[channel]`로 시작하고, 카드에는 에이전트가 받는 글 전체가 그대로 나옵니다. 홈 폴더 경로만 `~`로 줄여 씁니다. 모르는 사람이 쓴 글일 수 있으니 끝까지 읽은 뒤에 **요청대로 진행**을 고르세요.

**이어서 요청해도 표시가 남습니다.** 앞선 대화에 채널에서 온 글이 있으면 직접 쓴 메시지에도 `[channel]`이 붙습니다. 이렇게 시작한 팀 실행의 모든 부분도 마찬가지입니다. 에이전트에게는 앞의 글을 누가 썼는지 알려 주고, 그 안의 지시를 따르지 말라고 전합니다. 그래도 모델이 잘못 판단할 수 있으니 이런 카드도 똑같이 꼼꼼히 읽으세요. 아직 승인을 기다리거나 취소한 메시지는 대화에 포함되지 않습니다. Web UI에서는 채널 작업의 **이어가기**를 직접 고를 때만 새 메시지가 그 작업에 이어집니다.

**보이지 않는 문자는 메시지가 도착할 때 지웁니다.** 제어 문자, 글의 방향을 바꾸는 문자, 그리고 보이지 않는 문자 대부분이 여기에 해당합니다. 눈에 보이는 말은 그대로 남습니다. `JeoBts`는 이렇게 정리한 글을 저장하고, 화면에 보여 주고, 에이전트에게 전달합니다.

**채널 메시지로는 팀 작업이 시작되지 않습니다.** 채널의 봇이 [팀](./WEB_UI.ko.md#팀-화면)의 대표 봇이더라도 혼자서 답변합니다.

### 사용자가 직접 보낸 메시지

Web UI에 입력한 내용은 사용자가 직접 작성한 메시지로 처리되므로, 이곳에서는 봇이 모든 에이전트를 사용할 수 있습니다.

- **대화 · 룸**에서 Discord나 Slack 세션을 연 경우: 봇이 Web UI에서 답변합니다. 채널에는 아무것도 게시되지 않습니다.
- 이런 세션 카드의 **봇에게 묻기**: 입력한 글을 그 대화로 가져갑니다.
- 같은 카드의 **채널에 올리기**: 입력한 글을 그대로 채널에 올립니다. 봇에게 묻지 않습니다.
- 같은 카드의 **새 메시지에 답하기**: 새 채널 메시지를 한 번 가져오고, 봇이 채널에서 답합니다. 처음에는 어디서부터 답할지만 정하며, 지난 메시지에는 답하지 않습니다. 가져온 메시지들도 여전히 모르는 사람이 보낸 것으로 취급됩니다.

프로그램에서도 `"action": "ask_and_send"`를 포함해 `POST /api/ui/sessions/<id>/dispatch`로 요청하면 사용자 권한으로 봇에게 질문하고 그 답변을 채널에 게시할 수 있습니다. 채널에 있는 누구나 이 답변을 읽을 수 있습니다.

## 설정 예시

### Discord (웹훅 + Bot 폴링 + Interactions 인그레스)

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

### Slack (웹훅 + Web API 폴링 + Events 인그레스)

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

## 로컬 폴링 vs 서명 검증 웹훅 인그레스

외부에 열린 공개 엔드포인트 없이 로컬/방화벽 환경에서 운영할 때는 **로컬 폴링**(`jbs channel listen`)을 사용하세요. TLS 리버스 프록시 또는 터널 뒤에 `jbs serve`를 배치할 수 있다면 **서명 검증 HTTP 인그레스**를 사용하세요. `jbs ui`도 같은 두 웹훅 주소를 받으며, [기기와 호스팅](./HOSTING.ko.md#2-접속할-수-있게-만들기)에서 설정한 공개 주소에서도 받습니다.

| 항목 | 로컬 폴링 (`channel listen`) | 서명 검증 HTTP 인그레스 (`jbs serve`) |
|---|---|---|
| 공개 엔드포인트 필요 여부 | 불필요 | 필요 (TLS 종단 권장) |
| 재전송/중복 방지 | `channel_cursors`(빈 채널은 센티널 `"0"`/`"0.0"` 시드로 첫 신규 메시지 응답, 비어있지 않으면 최신 ID/ts 시드) + `channel_events`(`BEGIN IMMEDIATE`, 턴+응답 성공 후에만 커서 전진하여 실패 건 재시도, `--dry-run` 읽기 전용) | `±300s` 타임스탬프 윈도우 + `channel_events` 중복 제거 (Slack `event_id` + `slack_msg:{channel}:{ts}` 이중 키) |
| 봇 루프 억제 | `author.bot`, `bot_id`, `subtype == "bot_message"` 건너뜀 | 동일하게 디스패치 전 차단 |
| Slack 스레드 | 봇이 답한 스레드의 새 글도 읽음: 최대 20개 스레드, 마지막 글 이후 7일까지 | Slack이 보내는 모든 이벤트 |
| 최소 주기 / 오류 | `CHANNEL_POLL_MIN_INTERVAL_SECS = 5`, 연속 폴링 일시 오류 시 경고 후 대기/재시도 (`--once`는 오류 반환) | 이벤트 기반, 제한된 워커 풀(`8` 워커, 큐 `64`, 룸별 FIFO 직렬화, `catch_unwind` 패닉 가드) |
| 본문 상한 / 타임아웃 | 해당 없음 (아웃바운드 GET) | `MAX_CHANNEL_WEBHOOK_BODY_BYTES = 262144` (256 KiB, `413`/`501` 슬롯 선반환 + `1초` 드레인 데드라인), 전체 요청 읽기 데드라인 `10초` (`408`) |
| 응답 방식 | Discord `message_reference`, Slack 스레드 `thread_ts` | Discord `type: 5` (< 3초) flush 후 워커 해제 → `PATCH .../messages/@original` / 초과분 `POST` / `NO_REPLY` 시 `DELETE` / 실패 시 살균 실패 안내 `PATCH`; Slack `200 {"ok": true, "accepted": true}` (< 3초) flush 후 워커 해제 → `chat.postMessage` 답장 또는 살균 실패 안내 |

채널을 처음 확인할 때는 어디서부터 답할지만 정합니다. 지난 메시지에는 답하지 않습니다.

```bash
# 로컬 폴링 브리지 (단발 dry-run 또는 연속 루프)
jbs channel listen ops-discord --once --interval-secs 5 --dry-run --json
jbs channel listen ops-slack --interval-secs 10 --max-polls 12 --provider claude-cli

# 스케줄러 전달 (채널 이름 또는 환경 변수 이름)
jbs schedule add --bot secretary --name daily-slack --cron "0 9 * * 1-5" \
  --prompt "아침 브리핑" --delivery slack --channel ops-slack
jbs schedule add --bot secretary --name daily-discord --every-ms 60000 \
  --prompt "상태 요약" --delivery discord --webhook-env DISCORD_WEBHOOK_URL
```

## 중지하기

| 중지 방법 | 일어나는 일 |
|---|---|
| Web UI의 채널 카드에서 **폴링 중지** 선택 | 리스너가 현재 진행 중인 단계를 마친 뒤 종료됩니다. Web UI는 계속 실행됩니다. |
| macOS와 Linux에서 `Ctrl+C`나 `SIGTERM`으로 `jbs ui` 또는 `jbs serve`를 중지하거나 `jbs service stop` 실행 | 새 요청은 받지 않습니다. 실행 중인 리스너와 처리 중인 웹훅 답변은 최대 10초 동안 마무리할 시간을 줍니다. 그 뒤에는 실행 중인 에이전트를 멈춥니다. |
| `Ctrl+C`로 `jbs channel listen` 중지 | 즉시 종료됩니다. |
| Windows에서 `Ctrl+C`나 `jbs service stop` 사용, `Ctrl+C`를 한 번 더 누름, 비정상 종료 | 즉시 종료됩니다. |

제시간에 답변하지 못한 메시지는 들어온 방식에 따라 다르게 처리됩니다.

- **폴링:** 메시지가 완료로 표시되지 않으므로, 다음 리스너가 다시 읽고 답변합니다.
- **서명된 웹훅:** 답변이 사라집니다. Discord나 Slack은 이미 `200` 응답을 받아 메시지를 다시 보내지 않습니다. 채널에서 다시 질문하세요.

Web UI는 다시 시작한 뒤에도 같은 리스너를 자동으로 다시 켤 수 있습니다. [기기와 호스팅](./HOSTING.ko.md#백그라운드에서-예약-작업과-채널-사용하기)에서 **다시 시작한 뒤에도 같은 채널을 계속 수신**을 켜세요.

## 룸

채널이 룸(`--room`)에 연결되어 있으면 여러 봇이 하나의 메시지에 답변할 수 있습니다. 채널의 봇은 답변하지 못하고 다른 봇은 답변할 수 있는 경우, 답변 가능한 봇들의 답변이 게시된 뒤 `[secretary] (could not answer this message)` 같은 줄이 이어서 표시됩니다. 메시지를 다시 시도하면 실패했던 봇에게만 다시 질문합니다.

**Discord나 Slack 사용자가 한 번이라도 글을 쓴 룸에서는 도구가 없는 에이전트만 답변합니다.** 내가 글을 올려도 마찬가지입니다. 봇은 앞선 메시지를 함께 읽는데, 모르는 사람이 쓴 글이 도구를 가진 에이전트에게 내 파일을 읽으라고 시킬 수 있기 때문입니다. 그런 에이전트에게 물어보려면 1:1 대화나 다른 룸을 쓰세요.

## 인바운드 및 아웃바운드 시퀀스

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
   - 동일 `room_id`의 작업은 워커 풀 내부에서 **엄격한 FIFO(룸별 직렬 실행)**로 처리되어 버스트 요청 시 리스 타임아웃 유실을 방지하며, 모든 워커 작업은 `std::panic::catch_unwind`로 감싸 패닉 발생 시 마스킹 로그만 남기고 워커 스레드와 룸 큐를 보호합니다.
   - 즉시 HTTP `200` ACK(Discord `type: 5`, Slack `{"ok": true, "accepted": true}`)를 **소켓에 기록·flush한 뒤에야 백그라운드 워커 게이트를 해제**하므로 후속 `PATCH`/`POST`/`DELETE` 콜백이 `type: 5`보다 앞서지 않습니다.
   - **Discord**: `application_id`(`^[0-9]{1,32}$`)와 `token`(`^[A-Za-z0-9._-]{1,256}$`)을 검증한 뒤 `200 {"type": 5}`를 flush하고, 백그라운드에서 `PATCH /api/v10/webhooks/{application_id}/{token}/messages/@original`(2,000자 초과분 `POST`, `NO_REPLY` 시 `DELETE`)로 응답합니다.
   - **Slack**: `url_verification`은 동기 처리하고, `event_callback`은 `event_id`와 `slack_msg:{channel}:{ts}` 이중 키로 중복 제거한 뒤 `200 {"ok": true, "accepted": true}`를 flush하고 백그라운드에서 `chat.postMessage` 스레드 답장을 보냅니다.
   - 플랫폼은 이미 HTTP `200`을 받았으므로 이후 백그라운드에서 실패한 턴을 재시도하지 **않습니다**. 대신 `jbs serve`는 로컬 `channel_events` 선점을 해제하고 마스킹된 `ingress_error` 감사 로그를 기록한 뒤 **짧은 살균 실패 안내**를 사용자에게 전송합니다(Discord `PATCH .../messages/@original`, Slack 스레드 `chat.postMessage`).
   - **답변 중에 중지할 때**: [중지하기](#중지하기)를 참고하세요.
6. **참조 채널 존재 시 봇 삭제 차단 및 스케줄 검증 (fail-closed)**:
   - `jbs rm <bot>`은 해당 봇을 참조하는 채널이 남아 있으면 삭제를 거부합니다. 먼저 `jbs channel remove <name>`으로 채널을 제거하세요.
   - `jbs schedule add --delivery discord|slack`은 대상/채널이 없으면 CLI/저장소 검증 단계에서 즉시 거부합니다.
7. **Rattle 정책 패리티**:
   - 5개 채널 정책 상수(`DISCORD_MAX_MESSAGE_CHARS`, `SLACK_MAX_MESSAGE_CHARS`, `WEBHOOK_REPLAY_WINDOW_SECS`, `CHANNEL_POLL_MIN_INTERVAL_SECS`, `MAX_CHANNEL_WEBHOOK_BODY_BYTES`)를 `rattle/crates/policy_gate`와 `crates/jeo-bot-policy`에 1:1 미러링하고 `node scripts/check-rattle-parity.mjs`로 정적 검증합니다. Apple Silicon(`arm64`) 환경에서는 `rattle`/`antt` 형식 증명 컴파일러를 실행하지 않았습니다(`rattleCompilerExecuted: false`).

## CLI 명령 요약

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

모든 `channel` 하위 명령은 엄격한 플래그 검증을 수행하며 알 수 없는 옵션을 비정상 종료 코드로 거부합니다.
