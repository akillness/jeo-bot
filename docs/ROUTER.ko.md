# 스마트 라우터, 자동 폴백, `jeo-bot setup` 마법사 및 호환 프록시

`jeo-bot`은 zero-`unsafe` 및 환경 변수 전용 시크릿 정책을 유지하는 **스마트 라우터**(`provider = "router"`), 대화형/비대화형 **`jeo-bot setup`** 마법사, 서킷 브레이커 기반 자동 폴백 엔진, 그리고 `jeo-bot serve`에서 제공되는 **OpenAI / Anthropic 호환 HTTP 프록시**를 포함합니다.

[English](./ROUTER.md) · [한국어](./ROUTER.ko.md)

## 아키텍처

```mermaid
flowchart TD
    Clients["CLI / 룸 / 스케줄러 / 채널 / OpenAI & Anthropic SDK / Claude Code"] --> Entry["ask|room|schedule|channel 또는 /v1/chat/completions /v1/messages"]
    Entry --> Auth["Bearer / x-api-key ct_eq + Origin CSRF + 레이트 리밋 + 1 MiB 제한"]
    Auth --> Classify["Zero-LLM 작업 분류기 (Fast | Balanced | Coding | Reasoning)"]
    Classify --> Rank["전략 정렬기 (task_auto | priority | cost | local_first)"]
    Rank --> CB["서킷 브레이커 (router_health, threshold=3, cooldown=60s)"]
    CB --> Chain["폴백 체인 (max_fallback_hops=5, 데드라인 예산)"]
    Chain --> P1["claude-cli / anthropic"]
    Chain --> P2["openai / gemini / openrouter"]
    Chain --> P3["ollama (루프백 전용)"]
    Chain --> Audit["메타데이터 전용 router_audit (BEGIN IMMEDIATE, 시크릿 없음)"]
```

## 정책 상수 (Rattle 명세 1:1 미러)

| 상수 | 값 | 설명 |
|---|---:|---|
| `MAX_ROUTER_FALLBACK_HOPS` | `5` | 요청당 최대 업스트림 시도 횟수 |
| `ROUTER_CIRCUIT_BREAKER_THRESHOLD` | `3` | 쿨다운 진입까지의 연속 실패 횟수 |
| `ROUTER_CIRCUIT_BREAKER_COOLDOWN_SECS` | `60` | 서킷 브레이커 기본 쿨다운(초) |
| `MAX_PROXY_REQUEST_BODY_BYTES` | `1048576` | 프록시 요청 본문 1 MiB 상한 (`413` 슬롯 반환 후 1초 드레인) |
| `MAX_PROXY_MESSAGES` | `128` | 프록시 요청당 최대 메시지 수 |

> 참고: 정적 패리티는 `node scripts/check-rattle-parity.mjs`로 검증하며, 실제 `rattle`/`antt` 컴파일러 증명 실행은 x86-64 Linux + Bazel 환경이 필요합니다(`arm64`에서는 `rattleCompilerExecuted: false`).

## `jeo-bot setup` 빠른 시작

### 대화형 마법사 (TTY)

```bash
jeo-bot setup
```

마법사는 시크릿 값을 절대 출력하지 않고 불리언 상태만 탐지(`claude auth status`, `ANTHROPIC_API_KEY`/`OPENAI_API_KEY`/`GEMINI_API_KEY`/`OPENROUTER_API_KEY` 존재 여부, 선택적 Ollama 루프백 점검, Discord/Slack 환경 변수 존재 여부)한 뒤 아래 단계를 안내합니다.

1. `$JEO_BOT_HOME` (`~/.jeo-bot`) 초기화
2. 라우팅 전략(`task_auto`, `priority`, `cost`, `local_first`) 및 기본/폴백 프로바이더 선택
3. 선택적으로 `router` 기반 기본 읽기 전용 비서 봇 생성
4. 선택적으로 환경 변수 이름만으로 Discord/Slack 채널 연결
5. 원자적 `0600` `$JEO_BOT_HOME/router.json` 저장 및 즉시 실행 가능한 `ask` / `serve` 예제 출력

### 비대화형 및 읽기 전용 드라이런

```bash
# 파일 생성 없이 탐지 결과 및 예정 설정만 확인
jeo-bot setup --non-interactive --dry-run --json

# 스크립트/CI 환경 적용
jeo-bot setup --non-interactive --yes \
  --strategy task_auto \
  --providers claude-cli,anthropic,openai,gemini \
  --default-bot secretary \
  --json
```

## `jeo-bot router` 서브커맨드

```bash
jeo-bot router init --strategy task_auto --providers claude-cli,openai,gemini --force
jeo-bot router show --json

# 라우트 추가 (환경 변수 이름만 허용, 공식 HTTPS 호스트 또는 루프백 Ollama만 허용)
jeo-bot router add --provider openai --model gpt-4o-mini \
  --profile fast --profile cheap --priority 20 --cost low \
  --api-key-env OPENAI_API_KEY --max-context 128000 --cooldown-secs 60

# 상태/감사 테이블을 변경하지 않는 라우팅 시뮬레이션
jeo-bot router test --prompt "이 Rust 함수를 리팩토링해줘" --profile coding --dry-run --json

# 가용성, 서킷 브레이커 쿨다운, 폴백 통계 조회
jeo-bot router status --json

# 헬스 / 쿨다운 초기화
jeo-bot router reset-health --provider openai
jeo-bot router remove --provider openai --model gpt-4o-mini
```

### CLI, 룸, 스케줄러, 채널 연동

```bash
jeo-bot ask secretary "파서를 리팩토링해줘" --provider router --profile coding --dry-run --json
jeo-bot doctor --json   # router_configured 및 router_available_routes 포함
```

`--json` 응답에는 시크릿이 없는 `router_trace`(`selected_provider`, `selected_model`, `profile`, `task_kind`, `strategy`, `fallback_attempts`, `fallback_used`, `latency_ms`, `attempts`)가 포함됩니다.

## 자동 폴백 및 서킷 브레이커 동작

- **자동 전환 대상**: HTTP `429`, `408`, `500`, `502`, `503`, `504`, `529`, `401`, `403`, 타임아웃, 전송/연결 오류, CLI rate-limit/overloaded/auth 오류.
- **결정론적 `400` 오류**: 무조건 재시도하지 않습니다. 컨텍스트/토큰 초과 오류이면서 뒤에 더 큰 `max_context_tokens`를 가진 라우트가 있을 때만 상위 컨텍스트 라우트로 전환합니다.
- **서킷 브레이커**: 연속 `3`회(`ROUTER_CIRCUIT_BREAKER_THRESHOLD`) 실패 시 `cooldown_secs`(기본 `60`초) 동안 건너뛰며, 모든 가용 라우트가 쿨다운 상태일 때만 만료 시각이 가장 빠른 라우트로 폴백합니다. 1회 성공 시 연속 실패와 쿨다운이 즉시 해제됩니다.
- **데드라인 예산**: 전체 남은 제한 시간을 각 폴백 시도에 전달하며 최대 `MAX_ROUTER_FALLBACK_HOPS`(`5`)회까지만 시도합니다.
- **저장소**: `router_health`와 메타데이터 전용 `router_audit`(프롬프트 본문 및 평문 시크릿 제외)를 `PRAGMA secure_delete = ON` + `BEGIN IMMEDIATE` 트랜잭션으로 갱신합니다.

## 보안 모델

- **환경 변수 전용 시크릿**: `router.json`과 SQLite에는 평문 API 키를 저장하지 않으며, 모든 `api_key_env`는 `^[A-Z][A-Z0-9_]{1,63}$` 검증을 통과해야 합니다(거부된 값은 오류 메시지에 재출력 금지).
- **엄격한 SSRF 호스트 핀닝**: 클라우드 프로바이더는 공식 HTTPS 호스트(`api.anthropic.com`, `api.openai.com`, `generativelanguage.googleapis.com`, `openrouter.ai`)만 허용하며 명시적 포트, IP 리터럴, userinfo(`@`)를 차단합니다. `ollama`는 루프백(`127.0.0.1`, `localhost`, `::1`)만 허용하여 `169.254.169.254` 등 메타데이터 IP를 차단합니다.
- **프록시 인증 격리**: `Authorization: Bearer <token>` 또는 `x-api-key: <token>`을 상수 시간(`ct_eq`)으로 검증하며, 두 헤더가 불일치하면 `401`로 차단합니다. 프록시 토큰은 업스트림으로 **절대** 전달되지 않습니다.
- **오류 마스킹**: 모든 오류 응답과 감사 로그는 `env_filter::redact_secrets`를 거칩니다.

## OpenAI & Anthropic 호환 프록시 (`jeo-bot serve`)

```bash
jeo-bot serve --host 127.0.0.1 --port 7878
TOKEN="$(cat ~/.jeo-bot/daemon.token)"
```

지원 가상 `model` 값:
- `router`, `router:default`, `router:fast`, `router:coding`, `router:reasoning`, `router:cheap`, `router:local`
- `bot:<slug>` (해당 봇의 페르소나, Core/Recall 메모리, 스킬 라우팅 적용)
- `<provider>/<model>` (예: `openai/gpt-4o-mini`, `openrouter/anthropic/claude-3.5-sonnet`)

응답 헤더에 `X-Jeo-Provider`, `X-Jeo-Model`, `X-Jeo-Fallbacks`가 포함됩니다.

### `curl` 예제

```bash
curl -fsS http://127.0.0.1:7878/v1/models -H "Authorization: Bearer $TOKEN"
curl -fsS http://127.0.0.1:7878/v1/router/status -H "Authorization: Bearer $TOKEN"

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

### OpenAI SDK / Anthropic SDK / Claude Code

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
import anthropic
client = anthropic.Anthropic(base_url="http://127.0.0.1:7878", api_key=TOKEN)
msg = client.messages.create(
    model="router:reasoning",
    max_tokens=512,
    messages=[{"role": "user", "content": "위협 모델 초안 작성"}],
)
print(msg.content[0].text)
```

```bash
export ANTHROPIC_BASE_URL="http://127.0.0.1:7878"
export ANTHROPIC_API_KEY="$(cat ~/.jeo-bot/daemon.token)"
claude --model router:coding
```
