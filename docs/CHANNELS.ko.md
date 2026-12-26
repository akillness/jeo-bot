# Discord 및 Slack 채널 연동

`jeo-bot`은 `#![forbid(unsafe_code)]`, 경량 블로킹 의존성, 환경 변수 이름 전용 시크릿 정책을 유지하면서 **Discord** 및 **Slack** 채널의 아웃바운드 전송, 로컬 폴링 브리지, 스케줄러 전달, 서명 검증 HTTP 웹훅 인그레스(`jeo-bot serve`)를 지원합니다.

[English](./CHANNELS.md) · [한국어](./CHANNELS.ko.md)

## 빠른 개요

| 모드 | Discord | Slack |
|---|---|---|
| 아웃바운드 웹훅 | `https://discord.com/api/webhooks/...` 또는 `discordapp.com` | `https://hooks.slack.com/services/...` |
| 아웃바운드 Bot / Web API | `POST /api/v10/channels/{channel_id}/messages` (`Authorization: Bot`) | `POST /api/chat.postMessage` (`Authorization: Bearer`, `"ok": true` 엄격 확인) |
| 로컬 폴링 (`channel listen`) | `GET /api/v10/channels/{channel_id}/messages?after={cursor}` | `GET /api/conversations.history?channel={channel_id}&oldest={cursor}` |
| 서명 검증 HTTP 인그레스 (`jeo-bot serve`) | `POST /v1/channels/discord/interactions` (Ed25519) | `POST /v1/channels/slack/events` (HMAC-SHA256) |
| 스케줄러 전달 | `--delivery discord --channel <name>` 또는 `--webhook-env ENV` | `--delivery slack --channel <name>` 또는 `--webhook-env ENV` |

## 시크릿 모델: 환경 변수 이름만 저장

`jeo-bot`은 평문 토큰, 웹훅 URL, 사이닝 시크릿, Ed25519 키를 SQLite나 JSON에 **절대 저장하지 않습니다**. 모든 시크릿 인자는 `^[A-Z][A-Z0-9_]{1,63}$` 패턴의 환경 변수 이름만 허용하며, `xoxb-...`, `https://...`, Discord 토큰, 64자 hex 키 같은 원시 값은 즉시 거부됩니다.

`channel list`와 `channel show`는 환경 변수 **이름**과 불리언 상태(`set` / `missing`)만 출력하며 실제 값은 절대 노출하지 않습니다.

`DISCORD_*`, `SLACK_*`, `TELEGRAM_*` 및 링커 인젝션 변수는 `build_bot_child_env`에서 모두 차단되어 LLM/MCP 자식 프로세스로 전달되지 않습니다.

## 설정 예시

### Discord (웹훅 + Bot 폴링 + Interactions 인그레스)

```bash
export DISCORD_WEBHOOK_URL="https://discord.com/api/webhooks/<id>/<token>"
export DISCORD_BOT_TOKEN="<bot-token>"
export DISCORD_PUBLIC_KEY="<64-hex-ed25519-public-key>"

jeo-bot channel add ops-discord \
  --kind discord \
  --bot secretary \
  --webhook-env DISCORD_WEBHOOK_URL \
  --token-env DISCORD_BOT_TOKEN \
  --public-key-env DISCORD_PUBLIC_KEY \
  --channel-id 123456789012345678 \
  --allowed-channels 123456789012345678 \
  --allowed-users 987654321098765432 \
  --require-mention

jeo-bot channel show ops-discord
jeo-bot channel test ops-discord --dry-run --json
jeo-bot channel send ops-discord --message "릴리스 체크리스트 준비 완료"
```

### Slack (웹훅 + Web API 폴링 + Events 인그레스)

```bash
export SLACK_WEBHOOK_URL="https://hooks.slack.com/services/<T>/<B>/<X>"
export SLACK_BOT_TOKEN="xoxb-<token>"
export SLACK_SIGNING_SECRET="<signing-secret>"

jeo-bot channel add ops-slack \
  --kind slack \
  --bot secretary \
  --webhook-env SLACK_WEBHOOK_URL \
  --token-env SLACK_BOT_TOKEN \
  --signing-secret-env SLACK_SIGNING_SECRET \
  --channel-id C01234567 \
  --allowed-channels C01234567 \
  --allowed-users U01234567 \
  --require-mention

jeo-bot channel show ops-slack
jeo-bot channel test ops-slack --dry-run --json
jeo-bot channel send ops-slack --message "일일 브리핑" --thread-ts 1700000000.000100
```

## 로컬 폴링 vs 서명 검증 웹훅 인그레스

외부에 열린 공개 엔드포인트 없이 로컬/방화벽 환경에서 운영할 때는 **로컬 폴링**(`jeo-bot channel listen`)을 사용하세요. TLS 리버스 프록시 또는 터널 뒤에 `jeo-bot serve`를 배치할 수 있다면 **서명 검증 HTTP 인그레스**를 사용하세요.

| 항목 | 로컬 폴링 (`channel listen`) | 서명 검증 HTTP 인그레스 (`jeo-bot serve`) |
|---|---|---|
| 공개 엔드포인트 필요 여부 | 불필요 | 필요 (TLS 종단 권장) |
| 재전송/중복 방지 | `channel_cursors` + `channel_events` (`BEGIN IMMEDIATE`) | `±300s` 타임스탬프 윈도우 + `channel_events` 중복 제거 |
| 봇 루프 억제 | `author.bot`, `bot_id`, `subtype == "bot_message"` 건너뜀 | 동일하게 디스패치 전 차단 |
| 최소 주기 | `CHANNEL_POLL_MIN_INTERVAL_SECS = 5` | 이벤트 기반 |
| 본문 크기 상한 | 해당 없음 (아웃바운드 GET) | `MAX_CHANNEL_WEBHOOK_BODY_BYTES = 262144` (256 KiB) |
| 응답 방식 | Discord `message_reference`, Slack 스레드 `thread_ts` | Discord `type: 4` 응답, Slack 스레드 Web API 답장 |

```bash
# 로컬 폴링 브리지 (단발 dry-run 또는 연속 루프)
jeo-bot channel listen ops-discord --once --interval-secs 5 --dry-run --json
jeo-bot channel listen ops-slack --interval-secs 10 --max-polls 12 --provider claude-cli

# 스케줄러 전달 (채널 이름 또는 환경 변수 이름)
jeo-bot schedule add --bot secretary --name daily-slack --cron "0 9 * * 1-5" \
  --prompt "아침 브리핑" --delivery slack --channel ops-slack
jeo-bot schedule add --bot secretary --name daily-discord --every-ms 60000 \
  --prompt "상태 요약" --delivery discord --webhook-env DISCORD_WEBHOOK_URL
```

## 인바운드 및 아웃바운드 시퀀스

```mermaid
sequenceDiagram
    participant Platform as Discord 또는 Slack
    participant Serve as jeo-bot serve
    participant DB as SQLite WAL (BEGIN IMMEDIATE)
    participant Bot as 봇 또는 룸

    Platform->>Serve: POST /v1/channels/... (원문 바디 + 서명 헤더)
    Serve->>Serve: Origin, Transfer-Encoding, Content-Length <= 256 KiB 검사
    Serve->>Serve: JSON 파싱 전 HMAC-SHA256 (ct_eq) 또는 Ed25519 + +-300s 검증
    alt 서명 누락, 만료, 위조 또는 미설정
        Serve-->>Platform: 401 Unauthorized
    else 유효한 Slack url_verification 또는 Discord PING (type 1)
        Serve-->>Platform: 200 challenge 또는 type 1
    else 유효한 message / app_mention / interaction 이벤트
        Serve->>Serve: 봇 작성자 억제 및 allowed_channels / allowed_users / require_mention 검사
        Serve->>DB: INSERT OR IGNORE channel_events (상한 기반 정리)
        alt 중복 event_id / interaction.id
            Serve-->>Platform: 200 duplicate 응답 (재실행 안 함)
        else 신규 이벤트
            Serve->>Bot: ask(bot) 또는 room_post(room)
            Bot-->>Serve: 응답 텍스트
            Serve->>Serve: redact_secrets + 멘션 무력화 + UTF-8 분할 (2000/3500)
            Serve-->>Platform: 200 살균 응답 (또는 Slack chat.postMessage 스레드 답장)
        end
    end
```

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
   - 모든 아웃바운드 메시지(`--dry-run` 미리보기 포함)는 `redact_secrets`를 거칩니다.
   - 한글/이모지 멀티바이트 안전 UTF-8 문자 경계 분할: `DISCORD_MAX_MESSAGE_CHARS = 2000`, `SLACK_MAX_MESSAGE_CHARS = 3500`.
   - 멘션 무력화: Discord 페이로드는 항상 `"allowed_mentions": { "parse": [] }`를 포함하며, Slack 페이로드는 `<!everyone>`, `<!channel>`, `<!here>`(라벨 포함 형식 포함)를 보이지 않는 문자 없이 `&lt;!...&gt;`로 이스케이프합니다.
   - 제한된 `429 Retry-After` 재시도 (최대 2회, 대기 상한 5초).
4. **HTTP 스머글링 및 남용 방어**:
   - `Transfer-Encoding` 거부(`501`), 중복 `Host`/`Authorization`/`Content-Length`/서명 헤더 거부(`400`), 브라우저 `Origin` 차단(`403`, 웹훅 서버의 빈 `Origin`은 허용), IP별 레이트 리미트, `256 KiB` 본문 상한(`413`).
5. **참조 채널 존재 시 봇 삭제 차단 (fail-closed)**:
   - `jeo-bot rm <bot>`은 해당 봇을 참조하는 채널이 남아 있으면 삭제를 거부합니다. 먼저 `jeo-bot channel remove <name>`으로 채널을 제거하세요.
6. **Rattle 정책 패리티**:
   - 5개 채널 정책 상수(`DISCORD_MAX_MESSAGE_CHARS`, `SLACK_MAX_MESSAGE_CHARS`, `WEBHOOK_REPLAY_WINDOW_SECS`, `CHANNEL_POLL_MIN_INTERVAL_SECS`, `MAX_CHANNEL_WEBHOOK_BODY_BYTES`)를 `rattle/crates/policy_gate`와 `crates/jeo-bot-policy`에 1:1 미러링하고 `node scripts/check-rattle-parity.mjs`로 정적 검증합니다. Apple Silicon(`arm64`) 환경에서는 `rattle`/`antt` 형식 증명 컴파일러를 실행하지 않았습니다(`rattleCompilerExecuted: false`).

## CLI 명령 요약

```text
jeo-bot channel add <name> --kind discord|slack --bot <slug>
  [--room <room-id>] [--webhook-env ENV] [--token-env ENV]
  [--signing-secret-env ENV] [--public-key-env ENV] [--channel-id ID]
  [--allowed-channels CSV] [--allowed-users CSV]
  [--require-mention | --no-require-mention] [--json]
jeo-bot channel list [--json]
jeo-bot channel show <name> [--json]
jeo-bot channel remove <name> [--json]
jeo-bot channel test <name> [--message '...'] [--dry-run] [--json]
jeo-bot channel send <name> --message '...' [--thread-ts TS] [--dry-run] [--json]
jeo-bot channel listen <name> [--once] [--interval-secs N] [--max-polls N]
  [--dry-run] [--provider ...] [--model ...] [--json]
```

모든 `channel` 하위 명령은 엄격한 플래그 검증을 수행하며 알 수 없는 옵션을 비정상 종료 코드로 거부합니다.
