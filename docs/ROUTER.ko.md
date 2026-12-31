# 스마트 라우터, 자동 폴백, `jbs setup` 마법사 및 호환 프록시

`JeoBts`는 zero-`unsafe` 및 환경 변수 전용 시크릿 정책을 유지하는 **스마트 라우터**(`provider = "router"`), 대화형/비대화형 **`jbs setup`** 마법사, 서킷 브레이커 기반 자동 폴백 엔진, 그리고 `jbs serve`에서 제공되는 **OpenAI / Anthropic 호환 HTTP 프록시**를 포함합니다.

[English](./ROUTER.md) · [한국어](./ROUTER.ko.md)

> **라우터는 두 가지입니다.** 이 문서는 어떤 AI가 답할지 정하는 **모델 라우터**를 설명합니다. 어떤 봇이 요청을 맡을지는 **팀 라우터**가 정합니다. 팀 라우터는 설정(`jbs team ...`)이 따로 있습니다. 자세한 내용은 [봇 팀](./TEAM.ko.md)에서 확인할 수 있습니다. 팀 봇이 일할 때도 어떤 AI가 답할지는 여전히 그 봇의 모델 설정이 정합니다.

## 아키텍처

![라우터가 AI를 고르는 방법: 요청을 검사하고, 분류하고, 순서를 정하고, 실패하는 곳은 건너뛰고, 답이 없으면 다음 AI로 넘어갑니다](./assets/diagram-router-flow.ko.svg)

## 정책 상수 (Rattle 명세 1:1 미러)

| 상수 | 값 | 설명 |
|---|---:|---|
| `MAX_ROUTER_FALLBACK_HOPS` | `5` | 요청당 최대 업스트림 시도 횟수 |
| `ROUTER_CIRCUIT_BREAKER_THRESHOLD` | `3` | 쿨다운 진입까지의 연속 실패 횟수 |
| `ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS` | `60` | 서킷 브레이커 기본 쿨다운(초) |
| `MAX_PROXY_REQUEST_BODY_BYTES` | `1048576` | 프록시 요청 본문 1 MiB 상한 (`413` 슬롯 반환 후 1초 드레인) |
| `MAX_PROXY_MESSAGES` | `128` | 프록시 요청당 최대 메시지 수 |

> 참고: 정적 패리티는 `node scripts/check-rattle-parity.mjs`로 검증하며, 실제 `rattle`/`antt` 컴파일러 증명 실행은 x86-64 Linux + Bazel 환경이 필요합니다(`arm64`에서는 `rattleCompilerExecuted: false`).

## `jbs setup` 빠른 시작

### 대화형 마법사 (TTY)

```bash
jbs setup
```

마법사는 시크릿 값을 절대 출력하지 않고 불리언 상태만 탐지(`claude auth status`, `ANTHROPIC_API_KEY`/`OPENAI_API_KEY`/`GEMINI_API_KEY`/`OPENROUTER_API_KEY` 존재 여부, 선택적 Ollama 루프백 점검, Discord/Slack 환경 변수 존재 여부)한 뒤 아래 단계를 안내합니다.

1. `$JEO_BOT_HOME` (`~/.jeo-bot`) 초기화
2. 라우팅 전략(`task_auto`, `priority`, `cost`, `local_first`) 및 기본/폴백 프로바이더 선택
3. 대화할 봇 선택. 팀의 대표 봇을, 없으면 `secretary`를 추천합니다. 새 이름을 입력하면 라우터를 사용하는 읽기 전용 봇을 만들고 프로젝트 폴더를 묻습니다. 쓸 수 없는 이름이나 폴더를 입력하면 이유를 알려 주고 다시 묻습니다. `none`을 입력하면 건너뜁니다
4. 선택적으로 환경 변수 이름만으로 Discord/Slack 채널 연결
5. 원자적 `0600` `$JEO_BOT_HOME/router.json` 저장 후 다음 단계와 `jbs serve`용 export 출력. 이 파일은 마지막에 쓰므로 중간에 실패하면 `jbs setup`을 그대로 다시 실행하면 됩니다

### 비대화형 및 읽기 전용 드라이런

> 참고: `jbs setup`은 stdin이 TTY가 아닐 때 `--yes` / `--non-interactive`(또는 미리보기용 `--dry-run`)를 요구하며, 기존 `router.json`을 덮어쓰려면 `--force`가 필요합니다.

```bash
# 파일 생성 없이 탐지 결과 및 예정 설정만 확인
jbs setup --non-interactive --dry-run --json

# 스크립트/CI 환경 적용
jbs setup --non-interactive --yes \
  --strategy task_auto \
  --providers claude-cli,anthropic,openai,gemini \
  --default-bot secretary \
  --json
```

## `jbs router` 서브커맨드

```bash
jbs router init --strategy task_auto --providers claude-cli,openai,gemini --force
jbs router show --json

# 라우트 추가 (환경 변수 이름만 허용, 공식 HTTPS 호스트 또는 루프백 Ollama만 허용)
jbs router add --provider openai --model gpt-4o-mini \
  --profile fast --profile cheap --priority 20 --cost low \
  --api-key-env OPENAI_API_KEY --max-context 128000 --cooldown-secs 60

# 상태/감사 테이블을 변경하지 않는 라우팅 시뮬레이션
jbs router test --prompt "이 Rust 함수를 리팩토링해줘" --profile coding --dry-run --json

# 가용성, 서킷 브레이커 쿨다운, 폴백 통계 조회
jbs router status --json

# 헬스 / 쿨다운 초기화
jbs router reset-health --provider openai
jbs router remove --provider openai --model gpt-4o-mini
```

우선순위가 `1`인 라우트가 기본 AI입니다. 전략과 상관없이 가장 먼저 쓰지만, `--profile fast`처럼 용도를 정한 메시지는 예외입니다. `jbs provider select <name>`이나 웹 화면의 **기본으로 쓰기**로 정합니다.

### CLI, 룸, 스케줄러, 채널 연동

```bash
jbs ask secretary "파서를 리팩토링해줘" --provider router --profile coding --dry-run --json
jbs doctor --json   # router_configured 및 router_available_routes 포함
```

**Discord와 Slack에서 온 메시지**는 도구 없이 답하는 라우트로만 전달됩니다. 여기에는 `claude-cli`, `pi-cli`, `jeo-cli`와 API 또는 로컬 프로바이더가 포함됩니다. 이런 메시지가 오면 라우터는 `codex-cli`, `agy-cli`, `gemini-cli`, `opencode-cli`를 건너뜁니다. 이 에이전트들은 읽기 전용 모드에서도 컴퓨터의 파일을 읽을 수 있기 때문입니다. 허용된 라우트가 하나도 남지 않으면 명확한 오류와 함께 메시지를 거부합니다. 사용자가 직접 보낸 요청은 모든 라우트를 쓸 수 있습니다.

> 참고: `--model`은 `--provider router`와 함께 사용할 수 없습니다. `--profile <default|fast|coding|reasoning|cheap|local>`을 선택하거나 명시적 `--provider <name> --model <model>`을 사용하세요. `claude-cli` 어댑터는 `max_tokens` 및 `temperature`를 무시합니다.

`--json` 응답에는 시크릿이 없는 `router_trace`(`selected_provider`, `selected_model`, `profile`, `task_kind`, `strategy`, `fallback_attempts`, `fallback_used`, `latency_ms`, `attempts`)가 포함됩니다.

## 자동 폴백 및 서킷 브레이커 동작

- **자동 전환 대상**: HTTP `429`, `408`, `402`, `404`, `500`, `502`, `503`, `504`, `529`, `401`, `403`, 타임아웃, 전송/연결 오류, Claude CLI 한도/결제/API/연결 오류(`You've hit your limit`, `usage limit reached`, `5-hour limit`, `Credit balance is too low`, `quota exceeded`, `insufficient_quota`, `API Error: 500/502/503/504/529`, `internal server error`, `overloaded`, `Connection error`, `ECONNREFUSED`, `ECONNRESET`, `ETIMEDOUT`, `fetch failed`, rate-limit, auth 오류). 오류 분류는 시크릿 마스킹 **전에** 수행되어 API 키가 포함된 제한 메시지도 안전하게 폴백됩니다.
- **결정론적 `400` 오류**: 무조건 재시도하지 않습니다. 컨텍스트/토큰 초과 오류이면서 뒤에 더 큰 `max_context_tokens`를 가진 라우트가 있을 때만 상위 컨텍스트 라우트로 전환합니다.
- **서킷 브레이커**: 연속 `3`회(`ROUTER_CIRCUIT_BREAKER_THRESHOLD`) 실패 시 `cooldown_secs`(기본 `60`초) 동안 건너뛰며, 모든 가용 라우트가 쿨다운 상태일 때만 만료 시각이 가장 빠른 라우트로 폴백합니다. 1회 성공 시 연속 실패와 쿨다운이 즉시 해제됩니다. 명시적 `<provider>/<model>` 프록시 호출도 비활성 라우트 차단, 쿨다운 확인, `router_health`/`router_audit` 기록을 동일하게 적용합니다.
- **기본 타임아웃 및 홉별 데드라인 예산**: 전체 타임아웃 기본값은 **`120초`**(`claude-cli` 기본값과 동일)이며 `router.json`의 `default_timeout_secs`, 환경 변수 `JEO_BOT_ROUTER_TIMEOUT_SECS`, 명시적 `--timeout-secs` 순으로 재정의할 수 있습니다. 남은 후보 홉이 2개 이상이면 마지막이 아닌 홉마다 남은 시간의 50%(최소 `250 ms`)로 제한하여 첫 요청에서도 응답 없는 기본 라우트가 폴백을 굶기지 않도록 하며 최대 `MAX_ROUTER_FALLBACK_HOPS`(`5`)회까지만 시도합니다.
- **저장소**: `router_health`와 메타데이터 전용 `router_audit`(프롬프트 본문 및 평문 시크릿 제외)를 `PRAGMA secure_delete = ON` + `BEGIN IMMEDIATE` 트랜잭션으로 갱신합니다. `router.json` 변경(`setup`, `router init|add|remove`)은 `router-config` 리스로 직렬화됩니다.

## 보안 모델

- **환경 변수 전용 시크릿**: `router.json`과 SQLite에는 평문 API 키를 저장하지 않으며, 모든 `api_key_env`는 `^[A-Z][A-Z0-9_]{1,63}$` 검증을 통과해야 합니다(거부된 값은 오류 메시지에 재출력 금지).
- **엄격한 SSRF 호스트 핀닝**: 클라우드 프로바이더는 공식 HTTPS 호스트(`api.anthropic.com`, `api.openai.com`, `generativelanguage.googleapis.com`, `openrouter.ai`)만 허용하며 명시적 포트, IP 리터럴, userinfo(`@`)를 차단합니다. `ollama`는 루프백(`127.0.0.1`, `localhost`, `::1`)만 허용하여 `169.254.169.254` 등 메타데이터 IP를 차단합니다.
- **프록시 인증 격리**: `serve`는 `Authorization: Bearer <token>`이나 `x-api-key: <token>`을 상수 시간 비교(`ct_eq`)로 검증합니다. 사용자 토큰을 허용하며, `jbs proxy-key`로 얻은 프록시 키는 모델, 채팅, 메시지 라우트에서만 허용합니다. 두 헤더를 함께 보냈는데 값이 다르면 요청을 차단합니다(`401`). 두 키는 업스트림으로 **절대** 전달되지 않습니다.
- **오류 마스킹**: 모든 오류 응답과 감사 로그는 `env_filter::redact_secrets`를 거칩니다.

## OpenAI & Anthropic 호환 텍스트 전용 채팅 프록시 (`jbs serve`)

> **지원 범위 및 스트리밍 안내**: 이 프록시는 **텍스트 전용 OpenAI/Anthropic 채팅 프록시**입니다. 비어 있지 않은 `tools`, `functions`, `tool_choice`/`function_call`(`"none"` 제외), `tool`/`function` 메시지 역할, 비텍스트 콘텐츠 블록(`image`, `image_url`, `document`, `tool_use`, `tool_result` 등)은 HTTP `400`(`unsupported_feature` / `invalid_request_error`)으로 차단됩니다. 멀티턴 대화 이력은 HTTP 프로바이더로 그대로 전달되며 `claude-cli`에는 이스케이프된 역할 펜스로 직렬화되어 전달됩니다. `stream: true`는 업스트림 턴 완료 후 단일 델타를 전송하는 **버퍼형 SSE**(토큰 단위 스트리밍 및 keep-alive 미지원)입니다. 느린 LLM 완료 요청이 `GET /v1/models`, `GET /v1/router/status`, `/healthz` 및 서명된 Discord/Slack 웹훅을 막지 않도록 동시 완료 요청(`POST /v1/chat/completions`, `POST /v1/messages`)은 `MAX_CONNS`(`32`) 중 `16`개 슬롯으로 제한되며 초과 시 슬롯 선반환 `1초` 드레인과 함께 `503`을 반환합니다.

연결된 AI가 없으면 프록시는 `503`으로 응답하고 그 이유를 알려 줍니다(`/v1/chat/completions`에서는 `no_provider_configured` 코드). 연결된 AI가 있지만 `router.json`이 그 AI를 쓰지 않으면 코드는 `provider_not_routed`이고, 메시지에 이를 바꾸는 명령어가 나옵니다. 프록시는 답을 지어내지 않습니다. `router.json`이 없으면 `bot:<slug>`는 `jbs ask`와 마찬가지로 연결된 AI 중 하나를 사용합니다.

루프백 프록시를 실행합니다.

```bash
jbs serve --host 127.0.0.1 --port 7878
```

다른 터미널에서 프록시 키를 가져옵니다.

```bash
TOKEN="$(jbs proxy-key show 2>/dev/null)"
```

프록시 키로는 `GET /v1/models`, `POST /v1/chat/completions`, `POST /v1/messages`만 쓸 수 있고, 다른 기능은 열리지 않습니다. 다른 앱에는 이 키를 주고, `daemon.token`에 있는 토큰은 절대 주면 안 됩니다. 그 토큰은 모든 기능을 여는 사용자 토큰입니다. 다른 사람이 키를 보았다면 `jbs proxy-key rotate`를 실행합니다. 예전 키는 바로 쓸 수 없게 됩니다.

믿을 수 있는 앱에만 키를 주세요. 앱이 보낸 요청은 사용자의 요청으로 처리되므로, 답변하는 동안 이 컴퓨터의 파일을 읽을 수 있는 `codex` 같은 에이전트를 포함해 모든 라우트와 봇을 쓸 수 있습니다.

지원 가상 `model` 값:
- `router`, `router:default`, `router:fast`, `router:coding`, `router:reasoning`, `router:cheap`, `router:local`
- `bot:<slug>` (해당 봇의 페르소나, Core/Recall 메모리, 스킬 라우팅 적용)
- `<provider>/<model>` (예: `openai/gpt-4o-mini`, `openrouter/anthropic/claude-3.5-sonnet`)

응답 헤더에 `X-Jeo-Provider`, `X-Jeo-Model`, `X-Jeo-Fallbacks`가 포함됩니다.

### `curl` 예제

```bash
# 모델 목록 (가상 프로필 + 설정된 라우트 + bot:<slug>)
curl -fsS http://127.0.0.1:7878/v1/models \
  -H "Authorization: Bearer $TOKEN"

# OpenAI 호환 JSON
curl -fsS http://127.0.0.1:7878/v1/chat/completions \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:coding","messages":[{"role":"user","content":"Rust Result 타입 설명"}]}'

# OpenAI 호환 SSE 스트림
curl -N http://127.0.0.1:7878/v1/chat/completions \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:fast","stream":true,"messages":[{"role":"user","content":"안녕"}]}'

# Anthropic 호환 JSON (x-api-key 헤더)
curl -fsS http://127.0.0.1:7878/v1/messages \
  -H "x-api-key: $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:reasoning","max_tokens":512,"system":"간결하게 답하세요.","messages":[{"role":"user","content":"WAL과 롤백 저널 비교"}]}'

# Anthropic 호환 SSE 스트림
curl -N http://127.0.0.1:7878/v1/messages \
  -H "x-api-key: $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router","stream":true,"messages":[{"role":"user","content":"핑"}]}'
```

라우터 상태와 폴백 횟수를 확인하려면 `jbs router status --json`을 실행합니다. `GET /v1/router/status` 엔드포인트에서도 같은 내용을 볼 수 있지만, 이 주소는 프록시 키를 받지 않습니다.

### OpenAI SDK (Node / Python)

아래 Python 예제는 프록시 키로 `TOKEN`을 사용합니다. JavaScript 예제는 먼저 설정해 둔 변수에서 프록시 키를 읽습니다.

```bash
export JEO_BOT_TOKEN="$(jbs proxy-key show 2>/dev/null)"
```

```js
import OpenAI from "openai";
const client = new OpenAI({ baseURL: "http://127.0.0.1:7878/v1", apiKey: process.env.JEO_BOT_TOKEN });
const res = await client.chat.completions.create({
  model: "router:coding",
  messages: [{ role: "user", content: "SQL 쿼리 검토" }],
});
console.log(res.choices[0].message.content);
```

```python
from openai import OpenAI
client = OpenAI(base_url="http://127.0.0.1:7878/v1", api_key=TOKEN)
resp = client.chat.completions.create(
    model="router:fast",
    messages=[{"role": "user", "content": "안녕"}],
)
print(resp.choices[0].message.content)
```

### Anthropic SDK 및 텍스트 전용 CLI 사용

```python
import anthropic
client = anthropic.Anthropic(base_url="http://127.0.0.1:7878", api_key=TOKEN)
msg = client.messages.create(
    model="router:reasoning",
    max_tokens=512,
    messages=[{"role": "user", "content": "위협 모델 초안 작성"}],
)
print(msg.content[0].text)
```

> `tools` 기반 파일 읽기/수정 등 도구 호출형 코딩 에이전트 워크플로는 이 텍스트 전용 프록시에서 지원하지 않으며 HTTP `400`(`unsupported_feature`)으로 거부됩니다. 도구 호출이 필요한 작업은 `JeoBts`를 직접 사용하거나 도구 지원 엔드포인트를 사용하세요.
