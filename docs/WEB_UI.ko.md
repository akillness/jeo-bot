# `JeoBts` 내장 웹 UI 가이드

`jbs ui`는 빌드 단계 없는 루프백 전용 웹 대시보드를 `JeoBts` 바이너리에 내장(`include_str!`, 외부 CDN·외부 폰트·Node 빌드 없음)하여 제공합니다. `jbs tui` 및 `jbs tasks`와 동일한 SQLite WAL `state.db`(`SCHEMA_VERSION = 6`, `kg.db` v1과 분리)를 공유합니다.

> **버전 안내 (`v0.5.0`)**: Orca 기반 밝은 라이트 퍼스트 프레임 셸(`라이트`/`다크`/`자동`, `프레임`/`컴팩트`), 영속 세션별 봇 오케스트레이터(`bot_sessions` + `tasks.session_id`), Discord/Slack 실시간 폴링 커넥터 UI, 멀티봇 룸 UI, 모바일 하단 내비게이션 바 및 접이식 입력 옵션, 실시간 JEV 모드 전환기(`POST /api/ui/evolve/jev/mode`)를 포함합니다.

## 빠른 시작

```bash
# 기본 루프백 바인드(127.0.0.1:4789) 및 시작 시 CSPRNG 토큰 출력
jbs ui

# 특정 봇 고정 및 환경 변수 토큰 지정
jbs ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# 오프라인 드라이런 모드 또는 TaskExecutor 없는 조회 전용 대시보드
jbs ui --dry-run
jbs ui --no-executor

# 데몬/프록시(기본 127.0.0.1:7878)에서 백그라운드 TaskExecutor 없이 동일한 대시보드 활성화
jbs serve --ui
```

CLI 형식:

```bash
jbs ui [--bot <slug>] [--host 127.0.0.1] [--port 4789] [--token-env <VAR>] [--dry-run] [--no-executor] [--allow-non-loopback] [--rate-limit <n>]
```

- 존재하지 않는 명시적 `--bot <slug>`는 소켓 바인드 및 `TaskExecutor` 기동 전에 깔끔하게 오류로 종료됩니다.
- 기본 바인드는 `127.0.0.1:4789`입니다. 비-루프백 바인드는 `--allow-non-loopback`과 `--token-env <VAR>`를 통한 명시적 토큰(`32`자 이상)을 **모두** 지정하지 않으면 fail-closed로 거부됩니다.
- 비-루프백 바인드는 TLS 리버스 프록시 뒤에서 사용하지 않으면 베어러 토큰과 `jeo_ui_session` 쿠키(`Secure` 미설정 HTTP)가 평문으로 전송되며, 정확한 리터럴 `Host`/`Origin` 일치를 fail-closed로 검증합니다.
- `jbs serve --ui`는 백그라운드 `TaskExecutor`를 띄우지 않고 `serve`(기본 `http://127.0.0.1:7878/`, 단독 `jbs ui`는 `http://127.0.0.1:4789/`)에 동일한 내장 대시보드를 제공하며 동일한 토큰 검증 규칙(루프백 `16`자 / 비-루프백 `32`자 이상, 공백·제어문자 금지)을 적용합니다.

## 레이아웃 및 내비게이션

대시보드는 **Orca 기반 밝은 라이트 퍼스트 프레임 셸**(기본 `라이트` + `프레임`; 사이드바 하단에서 `라이트`/`다크`/`자동` 및 `프레임`/`컴팩트` 전환, `272px` 프레임 / `248px` 컴팩트 좌측 사이드바, `< 1024px` 슬라이드 드로어, `<= 768px` 고정 **5탭 모바일 하단 내비게이션**, `54px` 상단 바 및 우측 슬라이드 **작업 상세 인스펙터** 드로어)로 구성됩니다.

- **봇 스위처 및 활성 세션**: 인터랙티브 봇 카드(`+ 봇`, `D`/`S` 채널 배지, 일시정지 배지, 승인 대기 점) 및 **활성 세션** 빠른 전환 목록(1클릭으로 직접/Discord/Slack/멀티봇 룸 세션 즉시 이동).
- **그룹별 기능 메뉴** (입력창 외에서 숫자키 `1`–`8` 단축키 지원, `Esc`로 드로어/확인창 닫기):
  - *오케스트레이터*: **봇 세션** (`1`), **Discord · Slack** (`2`), **대화 · 룸** (`3`), **작업 · 확인함** (`4`)
  - *자가진화 · JEV*: **프로바이더 · JEV** (`5`), **스킬 승인** (`6`), **지식 · 온톨로지** (`7`), **브라우저 · CUA** (`8`)
- **모바일 우선 (`<= 768px`)**: 하단 내비게이션(`세션`, `채널`, `대화`, `작업`, `더보기`), 탭 가능한 `@bot` 상단 배지, `16px` 입력/선택기(iOS 줌 방지), `44px` 터치 영역, `env(safe-area-inset-*)` 여백, 단일 스크롤 대화 스레드 및 접이식 입력 `옵션` 토글.
- **상단 바**: 모바일 메뉴 버튼, 현재 뷰 제목 및 봇/사고 배지, 전역 **승인 대기(Needs you)** 바로가기 배지, 실시간 SSE 상태 배지, 새로고침.
- **보안 및 UX 개선**:
  - `NeedsConfirm` 버튼은 CLI `tasks confirm <id> 1` 및 TUI `/confirm`과 일치하는 **1부터 시작하는 라벨(`[1]`, `[2]`, `[3]`)**을 표시합니다(REST `POST /api/ui/tasks/<id>/confirm`의 `choice_index`는 기존과 동일하게 0-based).
  - 대화 입력창은 최근 완료된 턴(또는 명시적 **이어가기** 대상)의 `parent_task_id`를 자동 연결합니다(`×` 또는 `/new 초기화`로 해제).
  - 온톨로지 스냅샷 **롤백**은 오클릭 방지를 위해 인라인 2단계 확인 후에만 전송됩니다.
  - 인라인 SVG 아이콘은 `document.createElementNS("http://www.w3.org/2000/svg", ...)`로 안전하게 생성하며 `innerHTML`·인라인 `<style>` 없이 네이티브 `<progress>` 미터를 사용합니다.

## 스크린샷

아래 GIF는 목업·`--dry-run`·합성 데이터 없이 실제 `./target/release/jbs ui`와 로그인된 CLI 에이전트(`agy-cli` / `claude-cli`), 로컬 JEV 게이트웨이(`advisory` 모드), `tmux` 백엔드, 실제 `jbs evolve cua-eval` 영수증으로 녹화한 것입니다. 파란 점은 클릭 위치입니다.

![JeoBts 세션 · 봇 오케스트레이터](./assets/ui-orchestrator.gif)

*세션 · 오케스트레이터: 실시간 `tmux` 백엔드 배지, Direct/Discord/Slack/Room 필터, 세션별 모델/사고 수준 설정 및 워크스페이스 전환.*

![JeoBts Discord · Slack 채널](./assets/ui-channels.gif)

*Discord · Slack: 동적 HMAC-SHA256/Ed25519 웹훅 인그레스 URL, 환경 변수 준비 상태 배지, 커서 보존 편집, 실시간 폴링 제어 및 실제 `테스트`.*

![JeoBts 대화 · 멀티봇 룸](./assets/ui-chat.gif)

*대화 · 룸: 실시간 프롬프트 및 SSE 응답, **승인 요청 포함** 작업의 `[1]` 승인 실행, 멀티봇 룸 전환.*

![JeoBts 작업 · 확인함](./assets/ui-tasks.gif)

*작업 · 확인함: KPI 필터, 검색, 실시간 상태 배지, **상세** 작업 인스펙터.*

![JeoBts 스킬 승인](./assets/ui-skills.gif)

*스킬 승인: 목업 없는 실제 초기 상태이며 소유자 확인 기반 승격/복원을 지원합니다.*

![JeoBts 프로바이더 및 실시간 JEV 라우팅 화면 (한국어 밝은 Orca 모드)](./assets/ui-jev-ko-light.gif)

*프로바이더 · JEV (밝은 Orca, KO): 실제 로그인된 OAuth CLI, API/로컬 프로바이더 카드, 실시간 로컬 JEV `advisory` 모드 전환기 및 텔레메트리.*

![JeoBts 지식 · 온톨로지](./assets/ui-ontology.gif)

*지식 · 온톨로지: 목업 없는 실제 `kg.db` 용량 바, 불변성 검사, 드리프트 모니터링.*

![JeoBts 브라우저 · CUA](./assets/ui-cua.gif)

*브라우저 · CUA: 기본 비활성이며 실제 `jbs evolve cua-eval`의 `Receipt v2` 커버리지 `100%`(`2/2`), 두 시도 모두 `BLOCKED`입니다.*

<p align="center">
  <img src="./assets/ui-mobile-ko.gif" alt="JeoBts 모바일 웹 UI(밝은 모드, 한국어)" width="320" />
</p>

*모바일 (`390×844`, KO, 밝은 Orca 모드): 하단 내비게이션 바, 탭 가능한 `@secretary` 배지, 접이식 `옵션` 입력 제어, 슬라이드 드로어.*

## 보안 모델

| 계층 | 적용 내용 |
|---|---|
| 연결 예산 | 전용 `MAX_SSE_CONNS = 16` 예산(`MAX_CONNS = 32`, `MAX_PROXY_CONNS = 16`과 완전 분리). 연결 종료·오류·패닉 시 RAII drop guard로 즉시 반환. |
| Host, Origin 및 CSRF | 엄격한 `Host` 검증(DNS 리바인딩 방어), 정확한 루프백 `Origin`(`http://127.0.0.1:<port>`, `http://localhost:<port>`, `http://[::1]:<port>`), `Sec-Fetch-Site` 검사 및 모든 변경 `POST /api/ui/*` 경로(`POST /api/ui/auth` 제외)의 상수 시간 세션별 `X-Jeo-Csrf-Token` 헤더 검증을 강제합니다. 외부/유사/다른 포트 `Origin` 및 누락·불일치 CSRF는 HTTP `403`, 변경 경로의 `GET` 요청은 HTTP `405`를 반환합니다. 와일드카드 `*` CORS는 없습니다. |
| 인증 및 세션 쿠키 | 시작 시 1회 출력되는 CSPRNG 토큰(`getrandom`) 또는 `--token-env <VAR>` 토큰 사용(디스크·SQLite 미저장, 상수 시간 비교). `Authorization: Bearer <token>`(유효하지 않은 `Authorization` 헤더는 쿠키 폴백 없이 fail-closed 거부) 및 `POST /api/ui/auth`가 설정하는 `jeo_ui_session` 쿠키(`HttpOnly; SameSite=Strict; Path=/`)를 지원하여 브라우저 `EventSource`가 URL 쿼리 토큰 없이 인증합니다. 쿼리 문자열 `token`/`auth`/`api_key`/`api-key`/`x-api-key`/`apikey`/`access_token`/`authorization`/`bearer`/`jeo_ui_session`/`session`/`key`는 HTTP `400`으로 거부됩니다. |
| 응답 헤더 | 정적, UI API, UI 오류, SSE 응답 전체에 적용: `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`. (UI 라우팅 전 전송 계층 오류는 최소 JSON 오류로 즉시 종료됩니다.) |
| 에셋 및 페이로드 안전 | `include_str!` 내장 에셋(외부 CDN·폰트·Node 빌드 없음), `textContent` 전용 DOM 및 `createElementNS` SVG 아이콘(zero `innerHTML`/`outerHTML`/`insertAdjacentHTML`/인라인 JS/인라인 스타일), `redact_secrets` **이전**에 ANSI/C1/비가시·폭 없는 문자·BiDi(`is_invisible_or_bidi_char`)/OSC 52 제거(자가진화 REST/SSE 페이로드에는 `redact_secrets_and_pii` 추가 적용, 활성 토큰이 아닌 64자리 hex 해시 필드는 보존), REST·SSE 전반의 개행 분할 시크릿 및 활성 UI 토큰 마스킹, `bot.json`/`state.db` 저장 전 활성 UI 토큰 거부 적용. |

## REST API

초기 토큰 교환(`POST /api/ui/auth`)을 제외한 모든 `/api/ui/*` 경로는 Host/Origin/CSRF 검증 및 인증을 강제합니다.

| 엔드포인트 | 역할 |
|---|---|
| `POST /api/ui/auth` | 시작/`--token-env` 토큰을 `HttpOnly; SameSite=Strict; Path=/` `jeo_ui_session` 쿠키로 교환합니다. |
| `POST /api/ui/logout` | `jeo_ui_session` 쿠키/세션을 종료합니다. |
| `GET /api/ui/state` | 현재 대시보드 스냅샷(활성 봇, 기본값, 큐 요약, 런타임 플래그)을 조회합니다. |
| `GET /api/ui/tasks` | `?bot=<slug>&state=<state>&limit=<n>` 필터를 지원하는 작업 목록 조회. |
| `GET /api/ui/tasks/<id>` | 단일 작업 상세 및 관련 이벤트 이력 조회. |
| `POST /api/ui/tasks` | 새 작업을 적재합니다(`MAX_TASK_QUEUE_DEPTH = 64`, dry-run 하한, 라우터 `--model` 거부, 확인 위험 게이트 적용). |
| `POST /api/ui/tasks/<id>/confirm` | `NeedsConfirm` 작업의 선택지를 `BEGIN IMMEDIATE` 트랜잭션으로 원자적 확정합니다(REST `choice_index`는 0-based이며, Web UI 버튼·CLI `tasks confirm`·TUI `/confirm`은 모두 1부터 시작하는 `[1]`/`[2]`/`[3]` 라벨을 표시). |
| `POST /api/ui/tasks/<id>/cancel` | 비종료 작업을 취소합니다. |
| `POST /api/ui/bots/<slug>/config` | 모델/프로바이더 및 `ThinkingLevel`을 갱신합니다(라우터 `--model` 거부 및 `#[serde(alias = "xhigh")]` → `max` 매핑 적용). |
| `POST /api/ui/bots/<slug>/reset-chat` | 해당 봇의 프로세스 로컬 UI 표시 기준선(`/new` 컷오프)을 갱신합니다(`state.db` v6 스키마 미변경). `X-Jeo-Csrf-Token` 필수. |
| `GET /api/ui/evolve/overview` | 자가진화 통합 스냅샷 조회(JEV 라우팅 추적, 벌크헤드/서킷 브레이커, RTK 절감, 유휴 P2 평가, 온톨로지 드리프트·Ring-16 스냅샷, `kg.db` vs `256 MiB`, `NeedsConfirm`/격리 스킬, CUA 게이트). `?bot=<slug>` 선택 지원. |
| `POST /api/ui/evolve/jev/mode` | CSRF 보호 실시간 JEV 모드 전환(`off\|shadow\|advisory\|enforce`). `jev.json`을 갱신하고 SSE `evolve_update`를 발행합니다. |
| `GET /api/ui/orch` | 오케스트레이터 통합 부트스트랩(`orch`, `backends`, `sessions`, `channels`, `rooms`, `ingress_paths`). |
| `POST /api/ui/bots` | 봇 생성(`readonly`/`worktree-write`; HTTP `full`은 `403`). |
| `POST /api/ui/bots/<slug>/pause` · `/remove` | 봇 일시정지/재개 또는 제거(채널·세션 참조 시 `409`). |
| `GET\|POST /api/ui/sessions` | 영속 `bot_sessions`(`direct\|room\|discord\|slack`) 목록 조회 및 생성. |
| `POST /api/ui/sessions/<id>/update` · `/delete` · `/dispatch` | 세션 수정, 삭제, 프롬프트 디스패치(`direct` 작업, 비동기 `room` 전송, Discord/Slack `send`/`ask_and_send`/`poll_once`). |
| `GET\|POST /api/ui/channels` | Discord/Slack 채널 조회(환경 변수 준비 상태·커서·감사·폴링 상태 포함) 및 추가(환경 변수 이름 전용). |
| `POST /api/ui/channels/<name>/update` · `/remove` · `/test` · `/send` · `/reset-cursor` | 커서 보존 제자리 수정, 제거, 연결 테스트, 메시지 전송, 커서 초기화. |
| `POST /api/ui/channels/<name>/listen/start` · `/listen/stop` | 취소 가능한 백그라운드 `channel_listen_with_stop` 폴링 스레드 시작/중지. |
| `GET\|POST /api/ui/rooms` · `GET /api/ui/rooms/<id>` | 멀티봇 룸 조회·생성 및 상세(`room`, `messages`, `handoffs`). |
| `POST /api/ui/rooms/<id>/post` · `/stop` · `/remove` | 비동기 룸별 FIFO 전송(`202`), 원자적 시퀀스 펜스 중지, 참조 보호 제거(채널 연결 시 `409`). |
| `GET /api/ui/evolve/jev` | JEV 라우팅 결정, 벌크헤드/브레이커 상태, `Receipt v2` 감사 기록, RTK 압축 요약, 유휴 전용 P2 평가 카운터 조회. |
| `GET /api/ui/evolve/ontology` | 온톨로지 타입/술어/엔티티/엣지 수, 드리프트 비율, `drift_halted`, 불변성 위반, `kg.db` 용량 vs `256 MiB`, Ring-16 스냅샷 조회. |
| `GET /api/ui/evolve/skills` | `NeedsConfirm` 승격/은퇴 승인 카드(`content_sha256`, 린트 결과, 평가 지표, 유예 일수) 및 `.quarantine/` 목록 조회. |
| `GET /api/ui/evolve/cua` | 옵트인 CUA 게이트 상태(기본 `enabled = false`), `Receipt v2` 커버리지(`evaluated_count = 0`일 때 `null`), 최근 영수증 및 거부 로그 조회. `?bot=<slug>&limit=<n>` 선택 지원. |
| `POST /api/ui/evolve/ontology/rollback` | CSRF 보호 원자적 온톨로지 스냅샷 롤백(`{bot?, version}`, `version > 0`; `GET`은 `405`). SSE `evolve_update` 발행. |
| `POST /api/ui/evolve/skills/decision` | CSRF 보호 스킬 HITL 결정(`approve\|reject\|defer`). `owner_confirmed: true` 및 `expected_content_sha256` 필수, `jeo-bot-policy::skill_lifecycle_fsm` 및 `jeo-bot-kg` 경유. SSE `evolve_update` 발행. |
| `POST /api/ui/evolve/skills/restore` | CSRF 보호 `.quarantine/` 복원(`owner_confirmed: true` 및 `expected_content_sha256` 필수). SSE `evolve_update` 발행. |
| `GET /api/ui/agents` | 정제된 `LoginRouterSnapshot`(`?refresh=1` 선택) 조회 — `agy`/`claude`/`codex`/`jeo`(+ 확장 어댑터), `Discovered` vs `Catalog` vs 잠긴 모델, 마스킹된 Orca 계정 요약(원본 이메일 생략), `orca_selection_applies_to_direct_cli: false`, 안전한 CLI `login_hint` 명령 및 준비된 라우터 프로필 반환. |
| `GET /api/ui/providers` | 통합 OAuth + API/로컬 프로바이더 상태(`?refresh=1` 선택) 조회 — `oauth_providers`, `api_providers`(`has_stored_key`, `auth_source`, `api_key_env`, `default_model`, `base_url`, `supports_api_key`, `supports_keyless_local`, 키 원문 없음), 준비 개수, `router` 요약 반환. |
| `POST /api/ui/providers/configure` | CSRF 보호 API/로컬 프로바이더 설정(`provider`, `model`, `auth_source`, `0600` `credentials.json`에 저장되는 `api_key` 또는 `api_key_env`, SSRF 검증된 선택 `base_url`, `sync_router`). `llama-cpp`/`vllm`은 `local`(키 없음)·`stored_key`·`env_var` 3가지 인증 방식을 지원하며 `api_key`를 절대 재노출하지 않습니다. |
| `POST /api/ui/providers/test` | CSRF 보호 API/로컬 프로바이더 실시간 연결·모델 프로브 테스트(`provider`, 선택 `timeout_ms`). `api_key`를 절대 재노출하지 않습니다. |
| `POST /api/ui/providers/remove` | CSRF 보호 API/로컬 프로바이더 자격증명 제거(`sync_router: true` 시 관련 라우트 함께 제거). |
| `POST /api/ui/providers/select` | CSRF 보호 준비된 OAuth 또는 API/로컬 프로바이더·모델 선택(`bot` 지정 또는 기본 라우트 승격). 유효한 커스텀 모델 ID를 보존합니다. |
| `POST /api/ui/agents/refresh` | CSRF 보호 CLI 에이전트·공식 로그인 상태·탐색 모델 재점검. 대화형 TTY 로그인을 절대 실행하지 않습니다. |
| `POST /api/ui/agents/select` | CSRF 보호 Orca 계정 및/또는 기본 모델·역할(`chat\|coding\|both`) 선택을 엄격한 정책 검증과 함께 `router.json`에 반영. |
| `POST /api/ui/agents/sync-router` | CSRF 보호 비파괴 동기화로 로그인된 CLI 에이전트와 모델을 `router.json`(`default`, `coding` 프로필)에 추가. |
| `POST /api/ui/code` | CSRF 보호 코딩 에이전트 실행기(`bot`, `prompt`, 선택 `agent`, `model`, `workspace`, `thinking`, `dry_run`, `parent_task_id`). `validate_coding_workspace_path`, `ToolGate`, `Receipt v2`를 강제하고 클라이언트의 `confirm_owner`를 항상 무시하며, **모든** HTTP 출처 비드라이런 코딩 실행(`full` 봇 포함)에 HITL 승인(`NeedsConfirm` `[1]`/`[2]`/`[3]`)을 요구합니다(`full` 봇에 대한 HTTP `role=coding` 설정은 `403`으로 거부). 호스트 절대 워크스페이스 경로는 REST/SSE 응답 및 `bot_audit_events`에서 마스킹됩니다. |

`POST /api/ui/auth`를 제외한 모든 변경 `POST /api/ui/*` 경로는 `POST /api/ui/auth` 및 `GET /api/ui/state`가 반환하는 세션별 `X-Jeo-Csrf-Token` 헤더가 필수입니다(브라우저 저장소 미저장, JS 메모리에만 보관).

## SSE 실시간 스트림

`GET /api/ui/events`(선택적 `?bot=<slug>` 검증 쿼리로 `snapshot.evolve`와 `evolve_update`를 선택된 봇으로 스코핑; 잘못된 슬러그는 `400`, 미존재 봇은 `404`)는 브라우저의 지수 백오프 자동 재연결과 함께 실시간 서버 전송 이벤트를 제공합니다.

- 이벤트 종류: `snapshot`(`evolve`, `orch`, `backends`, `sessions`, `channels`, `rooms`, `ingress_paths` 포함), `task_update`, `needs_confirm`, `bot_update`, `orch_update`, `evolve_update`(`bot` 포함), `ping`.
- SPA에서 봇을 전환하면 기존 `EventSource`를 닫고 `/api/ui/events?bot=<slug>`로 재연결하며, `payload.bot !== state.selectedBot`인 `evolve_update`는 무시합니다.
- 짧은 SQLite WAL 읽기만 수행하며(`state.db`/`kg.db` 핸들을 프레임 전송·대기 전에 즉시 해제) 스트리밍 중 락을 유지하지 않습니다.
- `evolve_update`를 포함한 모든 프레임 전송 전에 세션 유효성을 재확인하여 로그아웃 시 열린 쿠키 SSE 스트림이 즉시 종료됩니다.
- 논블로킹 연결 해제 감지로 닫힌 탭의 `MAX_SSE_CONNS` 슬롯을 즉시 반환합니다.

## 전용 자가진화 · JEV 뷰 (한/영, 다크/라이트)

각 제어 평면 메뉴는 좌측 사이드바(`3`–`6`)의 전용 전체 폭 뷰를 사용하며, `textContent` 전용 한/영 DOM, 네이티브 `<progress>` 미터 및 클릭으로 펼치는 축약 `SHA-256`/영수증 해시 배지를 제공합니다.
1. **스킬 승인 (`3`)**: 명시적 `owner_confirmed` 체크박스(`decision:<bot>:<skill>:<content_sha256>` / `restore:<bot>:<batch>:<content_sha256>` 키로 해시 변경 시 체크 자동 해제), `content_sha256` 및 디스크 해시 불일치 경고, 린트 검출, 시각 평가 바(`d3_stage2_preserved_bps`, `rubric_score_bps`, `comparative_delta_bps`, `passed`, `jev_receipt_sha256`), 격리 유예 일수, `can_approve_promote`/`can_approve_retire` 제어, 승인/거절/보류 버튼, `.quarantine/` 복원 카드 및 등록 스킬 테이블.
2. **지식·온톨로지 (`4`)**: `drift_halted` 경고 배너, KPI 카드(타입/술어/엔티티/엣지/드리프트 점수), `kg.db` `256 MiB`(`max_page_count = 65536`) `<progress>` 용량 바, 불변성 위반 내역 및 **인라인 2단계 롤백 확인**이 적용된 Ring-16 스냅샷 타임라인.
3. **JEV 라우팅·압축 (`5`)**: 상단에 **OAuth 및 API 프로바이더 · 모델** 패널을 통합 제공하며, **OAuth CLI 프로바이더**(`[OAuth]` 배지, `JeoBts` 관리 계정 전환기[`applies_to_direct_cli: true`], 별도 Orca 호스트 선택기[`applies_to_direct_cli: false`], `프로바이더 새로고침`/`라우터 동기화`)와 **API · 로컬 프로바이더**(`openai`, `anthropic`, `gemini`, `openrouter`, `ollama`, `llama-cpp`, `vllm` 카드: 추천/커스텀 모델 ID 입력, `llama-cpp`/`vllm`용 `로컬(키 없음)` / `저장된 API 키` / `환경 변수` 3옵션 인증 선택기, 저장된 API 키 `0600` 비밀번호 필드 또는 환경 변수 이름, SSRF 검증 기본 URL, `저장`/`테스트`/`봇에 적용`/`기본 라우트`/`제거`; API 키 원문 재노출 및 브라우저 저장소 저장 금지)를 지원합니다. 하단에 런타임 모드, RTK 절감, 벌크헤드·유휴 P2 평가, 서킷 브레이커, 최근 라우팅 결정 및 `Receipt v2` 감사 기록을 표시합니다.
4. **브라우저·CUA (`6`)**: 기본 비활성 옵트인 안전 히어로(`jbs evolve cua-eval` 및 `/rpc` `cua.evaluate` 정책 게이트 연결; 외부 OS GUI 드라이버 미포함), 정직한 `Receipt v2` 커버리지(평가 0건 시 `0/0`), 허용/거부/`needs_confirm` KPI 카드, 가드레일 요약 및 최근 거부 기록.

### 동적 OAuth · API 모델 선택기 및 코딩 에이전트 입력기

- **모드 / 모델 선택기**: `GET /api/ui/providers`에서 동적으로 채워지며 라우터 프로필(`router:*`)과 함께 로그인된 CLI 모델을 **`OAuth 모델 [OAuth]`**(`agent:<kind>/<model>`) 그룹으로, 설정된 API/로컬 모델(기본 + 커스텀 + 추천)을 **`API · 로컬 모델 [API/로컬]`**(`pinned:<provider>/<model>`) 그룹으로 제공하고, 설정된 라우트 및 `Custom pinned…` 항목을 함께 제공합니다. 로그아웃된 에이전트는 잠금 상태로 표시되며 라이브 선택에서 제외됩니다. `opencode`는 검증된 읽기 전용/무셸 대화 플래그가 없어 **코딩 역할 전용**(`supports_chat: false`)입니다.
- **대화 ↔ 코딩 에이전트 역할 전환**: 입력기에서 **대화**(`POST /api/ui/tasks`)와 **코딩 에이전트**(`POST /api/ui/code`)를 전환하고 워크스페이스 경로와 `드라이런` 토글을 지정합니다. 드라이런은 명령 미리보기와 `Receipt v2` 해시를 인라인으로 표시하며, 쓰기 가능 실행은 정확한 `agent`, `model`, 마스킹된 워크스페이스가 표시된 `[1]`/`[2]`/`[3]` HITL 승인 카드를 SSE로 표시합니다.
- **CLI 프롬프트 전달 방식 (stdin vs argv)**: `claude`, `codex`, `pi`, `jeo chat`은 **stdin**으로 프롬프트를 전달하며, 비대화형 stdin을 지원하지 않는 CLI는 **argv**(`agy`는 `-p=<prompt>`, `jeo launch`, `gemini -p`, `opencode run -- <prompt>`)로 전달하므로 로컬 `ps` 노출 가능성을 고려해 argv 기반 CLI 프롬프트에는 비밀값을 넣지 마세요.

## `jbs tui` 및 `state.db` v6 실시간 동기화

`jbs ui`와 `jbs tui`는 SQLite WAL `state.db`(`SCHEMA_VERSION = 6`, `bot_sessions`, `tasks`/`task_events`/`options_json`/`session_id`; `kg.db` v1과 분리)를 공유하여 상태를 실시간 동기화합니다.

- **드라이런 격리 (`only_dry_run`)**: `--dry-run` 실행기는 `--dry-run`으로 저장된 작업만 수거하며 일반 대기 작업은 `queued` 상태로 남겨둡니다.
- **원자적 수거 및 임대**: 작업 claim과 lease는 SQLite `BEGIN IMMEDIATE` 트랜잭션 안에서 원자적으로 처리됩니다.
- **프로세스 범위 종료 및 주기적 고아 작업 복구**: `#![forbid(unsafe_code)]` 및 무의존성 제약으로 인해 `jbs ui`는 별도 POSIX `SIGINT`/`SIGTERM` 시그널 핸들러를 설치하지 않습니다. 프로그래밍 방식의 정상 종료 시에만 현재 프로세스가 소유한 실행 중 작업을 drain하며, 갑작스러운 `Ctrl-C`/`SIGTERM`은 즉시 종료되고 실행 중인 `TaskExecutor`의 주기적 dead-PID/lease 만료 복구가 방치된 `running` 작업을 자동 정리합니다.
- **양방향 TUI 동기화**: 실행 중인 `jbs tui`는 약 500 ms 주기로 `latest_task_event_id`를 짧은 SQLite WAL 읽기로 확인해 워터마크가 증가하면 태스크 목록과 `NeedsConfirm` 인박스를 자동 갱신하므로, Web UI에서 생성한 작업과 승인 요청이 수동 `/tasks` 없이 즉시 표시됩니다.
- 참고: UI에서 선택한 봇별 라우터 프로필 오버라이드와 `/new` `reset_after_task_id` 표시 기준선은 `state.db` v6에 저장되지 않는 프로세스 로컬 UI 상태입니다.

> 참고: `rattle/crates/task_fsm`과 미러링된 작업 상태·큐 상한은 정적 패리티 검사와 Rust 테스트로 검증되며, macOS `arm64` 환경에서는 `rattleCompilerExecuted: false`입니다.
