# `jeo-bot` 내장 웹 UI 가이드

`jeo-bot ui`는 빌드 단계 없는 루프백 전용 웹 대시보드를 `jeo-bot` 바이너리에 내장(`include_str!`, 외부 CDN·외부 폰트·Node 빌드 없음)하여 제공합니다. `jeo-bot tui` 및 `jeo-bot tasks`와 동일한 SQLite WAL `state.db`(`SCHEMA_VERSION = 5`, Stage 1 v4 작업 테이블 전체 보존; `kg.db` v1과 분리)를 공유합니다.

## 빠른 시작

```bash
# 기본 루프백 바인드(127.0.0.1:4789) 및 시작 시 CSPRNG 토큰 출력
jeo-bot ui

# 특정 봇 고정 및 환경 변수 토큰 지정
jeo-bot ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# 오프라인 드라이런 모드 또는 TaskExecutor 없는 조회 전용 대시보드
jeo-bot ui --dry-run
jeo-bot ui --no-executor

# 데몬/프록시에서 백그라운드 TaskExecutor 없이 동일한 대시보드 활성화
jeo-bot serve --ui
```

CLI 형식:

```bash
jeo-bot ui [--bot <slug>] [--host 127.0.0.1] [--port 4789] [--token-env <VAR>] [--dry-run] [--no-executor] [--allow-non-loopback] [--rate-limit <n>]
```

- 존재하지 않는 명시적 `--bot <slug>`는 소켓 바인드 및 `TaskExecutor` 기동 전에 깔끔하게 오류로 종료됩니다(Stage 1 N1 일치).
- 기본 바인드는 `127.0.0.1:4789`입니다. 비-루프백 바인드는 `--allow-non-loopback`과 `--token-env <VAR>`를 통한 명시적 토큰(`32`자 이상)을 **모두** 지정하지 않으면 fail-closed로 거부됩니다.
- 비-루프백 바인드는 TLS 리버스 프록시 뒤에서 사용하지 않으면 베어러 토큰과 `jeo_ui_session` 쿠키(`Secure` 미설정 HTTP)가 평문으로 전송되며, 정확한 리터럴 `Host`/`Origin` 일치를 fail-closed로 검증합니다.
- `jeo-bot serve --ui`는 백그라운드 `TaskExecutor`를 띄우지 않고 `serve`에 동일한 내장 대시보드를 제공하며 동일한 토큰 검증 규칙(루프백 `16`자 / 비-루프백 `32`자 이상, 공백·제어문자 금지)을 적용합니다.

## 보안 모델

| 계층 | 적용 내용 |
|---|---|
| 연결 예산 | 전용 `MAX_SSE_CONNS = 16` 예산(`MAX_CONNS = 32`, `MAX_PROXY_CONNS = 16`과 완전 분리). 연결 종료·오류·패닉 시 RAII drop guard로 즉시 반환. |
| Host, Origin 및 CSRF | 엄격한 `Host` 검증(DNS 리바인딩 방어), 정확한 루프백 `Origin`(`http://127.0.0.1:<port>`, `http://localhost:<port>`, `http://[::1]:<port>`), 모든 `/api/ui/*` 및 SSE 경로의 `Sec-Fetch-Site` CSRF 가드. 외부 `Origin`은 HTTP `403` 반환. 와일드카드 `*` CORS 없음(`Access-Control-Allow-Origin` 헤더 미전송). |
| 인증 및 세션 쿠키 | 시작 시 1회 출력되는 CSPRNG 토큰(`getrandom`) 또는 `--token-env <VAR>` 토큰 사용(디스크·SQLite 미저장, 상수 시간 비교). `Authorization: Bearer <token>`(유효하지 않은 `Authorization` 헤더는 쿠키 폴백 없이 fail-closed 거부) 및 `POST /api/ui/auth`가 설정하는 `jeo_ui_session` 쿠키(`HttpOnly; SameSite=Strict; Path=/`)를 지원하여 브라우저 `EventSource`가 URL 쿼리 토큰 없이 인증합니다. 쿼리 문자열 `token`/`auth`/`api_key`/`api-key`/`x-api-key`/`apikey`/`access_token`/`authorization`/`bearer`/`jeo_ui_session`/`session`/`key`는 HTTP `400`으로 거부됩니다. |
| 응답 헤더 | 정적, UI API, UI 오류, SSE 응답 전체에 적용: `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`. (UI 라우팅 전 전송 계층 오류는 최소 JSON 오류로 즉시 종료됩니다.) |
| 에셋 및 페이로드 안전 | `include_str!` 내장 에셋(외부 CDN·폰트·Node 빌드 없음), `textContent` 전용 DOM(zero `innerHTML`), `redact_secrets` **이전**에 ANSI/C1/비가시·폭 없는 문자·BiDi(`is_invisible_or_bidi_char`)/OSC 52 제거, REST·SSE 전반의 개행 분할 시크릿 및 활성 UI 토큰 마스킹, `bot.json`/`state.db` 저장 전 활성 UI 토큰 거부 적용. |

## REST API

초기 토큰 교환(`POST /api/ui/auth`)을 제외한 모든 `/api/ui/*` 경로는 Host/Origin/CSRF 검증 및 인증을 강제합니다.

| 엔드포인트 | 역할 |
|---|---|
| `POST /api/ui/auth` | 시작/`--token-env` 토큰을 `HttpOnly; SameSite=Strict; Path=/` `jeo_ui_session` 쿠키로 교환합니다. |
| `POST /api/ui/logout` | `jeo_ui_session` 쿠키/세션을 종료합니다. |
| `GET /api/ui/state` | 현재 대시보드 스냅샷(활성 봇, 기본값, 큐 요약, 런타임 플래그)을 조회합니다. |
| `GET /api/ui/tasks` | `?bot=<slug>&state=<state>&limit=<n>` 필터를 지원하는 작업 목록 조회. |
| `GET /api/ui/tasks/<id>` | 단일 작업 상세 및 관련 이벤트 이력 조회. |
| `POST /api/ui/tasks` | 새 작업을 적재합니다(`MAX_TASK_QUEUE_DEPTH = 64`, dry-run 하한, N1 라우터 거부, 확인 위험 게이트 적용). |
| `POST /api/ui/tasks/<id>/confirm` | `NeedsConfirm` 작업의 선택지를 `BEGIN IMMEDIATE` 트랜잭션으로 원자적 확정합니다. |
| `POST /api/ui/tasks/<id>/cancel` | 비종료 작업을 취소합니다. |
| `POST /api/ui/bots/<slug>/config` | 모델/프로바이더 및 `ThinkingLevel`을 갱신합니다(N1 라우터 거부 및 `#[serde(alias = "xhigh")]` → `max` 매핑 적용). |
| `POST /api/ui/bots/<slug>/reset-chat` | 해당 봇의 프로세스 로컬 UI 표시 기준선(`/new` 컷오프)을 갱신합니다(`state.db` v5 스키마 미변경). |

## SSE 실시간 스트림

`GET /api/ui/events`는 브라우저의 지수 백오프 자동 재연결과 함께 실시간 서버 전송 이벤트를 제공합니다.

- 이벤트 종류: `snapshot`, `task_update`, `needs_confirm`, `bot_update`, `ping`.
- 짧은 SQLite WAL 읽기만 수행하며 스트리밍 중 읽기 트랜잭션을 열어두지 않습니다.
- 논블로킹 연결 해제 감지로 닫힌 탭의 `MAX_SSE_CONNS` 슬롯을 즉시 반환합니다.

## `jeo-bot tui` 및 `state.db` v5 실시간 동기화

`jeo-bot ui`와 `jeo-bot tui`는 Stage 1 v4 테이블(`tasks`/`task_events`/`options_json`)을 보존하는 SQLite WAL `state.db`(`SCHEMA_VERSION = 5`; `kg.db` v1과 분리)를 공유하여 상태를 실시간 동기화합니다.

- **N1 (`only_dry_run` 격리)**: `--dry-run` 실행기는 `--dry-run`으로 저장된 작업만 수거하며 일반 대기 작업은 `queued` 상태로 남겨둡니다.
- **M2 (원자적 수거 및 임대)**: 작업 claim과 lease는 SQLite `BEGIN IMMEDIATE` 트랜잭션 안에서 원자적으로 처리됩니다.
- **N6 (프로세스 범위 종료 및 주기적 고아 작업 복구)**: `#![forbid(unsafe_code)]` 및 무의존성 제약으로 인해 `jeo-bot ui`는 별도 POSIX `SIGINT`/`SIGTERM` 시그널 핸들러를 설치하지 않습니다. 프로그래밍 방식의 정상 종료 시에만 현재 프로세스가 소유한 실행 중 작업을 drain하며, 갑작스러운 `Ctrl-C`/`SIGTERM`은 즉시 종료되고 실행 중인 `TaskExecutor`의 주기적 dead-PID/lease 만료 복구가 방치된 `running` 작업을 자동 정리합니다.
- **양방향 TUI 동기화**: 실행 중인 `jeo-bot tui`는 약 500 ms 주기로 `latest_task_event_id`를 짧은 SQLite WAL 읽기로 확인해 워터마크가 증가하면 태스크 목록과 `NeedsConfirm` 인박스를 자동 갱신하므로, Web UI에서 생성한 작업과 승인 요청이 수동 `/tasks` 없이 즉시 표시됩니다.
- 참고: UI에서 선택한 봇별 라우터 프로필 오버라이드와 `/new` `reset_after_task_id` 표시 기준선은 `state.db` v5에 저장되지 않는 프로세스 로컬 UI 상태입니다.

> 참고: `rattle/crates/task_fsm`과 미러링된 작업 상태·큐 상한은 정적 패리티 검사와 Rust 테스트로 검증되며, macOS `arm64` 환경에서는 `rattleCompilerExecuted: false`입니다.
