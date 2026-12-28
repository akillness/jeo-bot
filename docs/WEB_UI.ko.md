# `jeo-bot` 내장 웹 UI 가이드

`jeo-bot ui`는 빌드 단계 없는 루프백 전용 웹 대시보드를 `jeo-bot` 바이너리에 내장(`include_str!`, 외부 CDN·외부 폰트·Node 빌드 없음)하여 제공합니다. `jeo-bot tui` 및 `jeo-bot tasks`와 동일한 SQLite WAL `state.db`(`SCHEMA_VERSION = 5`, `kg.db` v1과 분리)를 공유합니다.

> **버전 안내 (`main` / `release/v0.4.0` vs 배포된 npm `v0.3.0`)**: `ui`, `serve --ui`, `tui`, `tasks`, `evolve`, `mcp call`, `account`, `auth`, `code`, `--thinking`, `--plain`은 `main` 및 `release/v0.4.0`에 있으며(`--version` 출력 `jeo-bot v0.4.0`, Cargo 소스 빌드 필요), 배포된 npm 패키지 및 GitHub Release 사전 빌드 바이너리는 `v0.4.0` GitHub Release / npm 배포 전까지 `v0.3.0`을 제공합니다.

## 빠른 시작

```bash
# 기본 루프백 바인드(127.0.0.1:4789) 및 시작 시 CSPRNG 토큰 출력
jeo-bot ui

# 특정 봇 고정 및 환경 변수 토큰 지정
jeo-bot ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# 오프라인 드라이런 모드 또는 TaskExecutor 없는 조회 전용 대시보드
jeo-bot ui --dry-run
jeo-bot ui --no-executor

# 데몬/프록시(기본 127.0.0.1:7878)에서 백그라운드 TaskExecutor 없이 동일한 대시보드 활성화
jeo-bot serve --ui
```

CLI 형식:

```bash
jeo-bot ui [--bot <slug>] [--host 127.0.0.1] [--port 4789] [--token-env <VAR>] [--dry-run] [--no-executor] [--allow-non-loopback] [--rate-limit <n>]
```

- 존재하지 않는 명시적 `--bot <slug>`는 소켓 바인드 및 `TaskExecutor` 기동 전에 깔끔하게 오류로 종료됩니다.
- 기본 바인드는 `127.0.0.1:4789`입니다. 비-루프백 바인드는 `--allow-non-loopback`과 `--token-env <VAR>`를 통한 명시적 토큰(`32`자 이상)을 **모두** 지정하지 않으면 fail-closed로 거부됩니다.
- 비-루프백 바인드는 TLS 리버스 프록시 뒤에서 사용하지 않으면 베어러 토큰과 `jeo_ui_session` 쿠키(`Secure` 미설정 HTTP)가 평문으로 전송되며, 정확한 리터럴 `Host`/`Origin` 일치를 fail-closed로 검증합니다.
- `jeo-bot serve --ui`는 백그라운드 `TaskExecutor`를 띄우지 않고 `serve`(기본 `http://127.0.0.1:7878/`, 단독 `jeo-bot ui`는 `http://127.0.0.1:4789/`)에 동일한 내장 대시보드를 제공하며 동일한 토큰 검증 규칙(루프백 `16`자 / 비-루프백 `32`자 이상, 공백·제어문자 금지)을 적용합니다.

## 레이아웃 및 내비게이션

대시보드는 **Orca 스타일 3-영역 글래스 셸**(데스크톱 `288px` 고정 좌측 사이드바, `< 1024px` 슬라이드 드로어, `56px` 프로스트 상단 바, 넓은 단일 포커스 작업 영역 및 토글 가능한 우측 **작업 상세 인스펙터** 드로어)로 구성됩니다.

- **봇 스위처**: 모노그램 아바타, `@slug`, 역할 설명, 승인 대기 점 배지가 있는 인터랙티브 봇 카드(전환 즉시 `?bot=<slug>` SSE 스코핑 및 사이드바 배지 갱신).
- **그룹별 기능 메뉴** (입력창 외에서 숫자키 `1`–`6` 단축키 지원, `Esc`로 드로어/확인창 닫기):
  - *워크스페이스*: **대화** (`1`), **작업·확인함** (`2`)
  - *자가진화 · JEV*: **스킬 승인** (`3`), **지식·온톨로지** (`4`), **JEV 라우팅·압축** (`5`), **브라우저·CUA** (`6`)
- **상단 바**: 모바일 메뉴 버튼, 현재 뷰 제목 및 봇/사고 배지, 전역 **승인 대기(Needs you)** 바로가기 배지, 실시간 SSE 상태 배지, 새로고침.
- **보안 및 UX 개선**:
  - `NeedsConfirm` 버튼은 CLI `tasks confirm <id> 1` 및 TUI `/confirm`과 일치하는 **1부터 시작하는 라벨(`[1]`, `[2]`, `[3]`)**을 표시합니다(REST `POST /api/ui/tasks/<id>/confirm`의 `choice_index`는 기존과 동일하게 0-based).
  - 대화 입력창은 최근 완료된 턴(또는 명시적 **이어가기** 대상)의 `parent_task_id`를 자동 연결합니다(`×` 또는 `/new 초기화`로 해제).
  - 온톨로지 스냅샷 **롤백**은 오클릭 방지를 위해 인라인 2단계 확인 후에만 전송됩니다.
  - 인라인 SVG 아이콘은 `document.createElementNS("http://www.w3.org/2000/svg", ...)`로 안전하게 생성하며 `innerHTML`·인라인 `<style>` 없이 네이티브 `<progress>` 미터를 사용합니다.

## 스크린샷

격리된 임시 홈의 100% 합성 멀티 봇 데이터와 로컬 `qev-gateway`(`qev-0.8b-text-Q8_0`) 실시간 텔레메트리로 구동 중인 `bde35cd7` `jeo-bot ui` 서버를 캡처한 화면입니다(시크릿·실제 토큰·개인 경로 없음).

![jeo-bot Web UI 대화 화면 다크 모드](./assets/ui-chat-dark.png)

*대화 (`1440×900`, 다크, EN): 모노그램 봇 스위처, 그룹별 6개 메뉴, 상단 `Needs you` 바로가기 배지 + `Live` SSE 상태, 인라인 `[1]`/`[2]`/`[3]` 배너, `parent_task_id` 이어가기 배지 및 플로팅 입력창.*

![jeo-bot Web UI 작업·확인함 및 작업 상세 인스펙터 다크 모드](./assets/ui-tasks-hitl-dark.png)

*작업·확인함 + 작업 상세 인스펙터 (`1440×900`, 다크, EN): `#4 NEEDS CONFIRM` 메타데이터(`router:default -> mock/mock-v1`, `medium`, `PARENT TASK #3`), `[1] Proceed` / `[2] Preview diff first` / `[3] Cancel`, 프롬프트 상세.*

![jeo-bot Web UI 스킬 승인 화면 다크 모드](./assets/ui-skills-hitl-dark.png)

*스킬 승인 (`1440×900`, 다크, EN): 소유자 HITL 승인 카드(`release-brief`, `D3 Stage-2 100.0% (10000 bps)`, `Rubric 94.0%`, `+620 bps`, `PASS`, 디스크 일치 `SHA-256` 및 영수증 배지, 체크박스, `Approve`/`Reject`/`Defer`) 및 격리 스킬 복원(`legacy-notes`).*

![jeo-bot Web UI JEV 라우팅·압축 화면 한국어 라이트 모드](./assets/ui-jev-routing-ko-light.png)

*JEV 라우팅·압축 (`1440×900`, 라이트, KO): 로컬 `qev-gateway` 실시간 `ADVISORY` 모드, RTK 절감(`48.8 KiB` / `~12,500` 추정 토큰 / `80%`), 유휴 P2 평가(`3 완료`), 줄바꿈 없는 서킷 브레이커 배지(`local_qev_gateway: closed`, `offline_fallback: closed`), 실시간 라우팅 결정(`132ms`–`233ms`), `Receipt v2` 감사.*

![jeo-bot Web UI 지식·온톨로지 화면 다크 모드](./assets/ui-ontology-dark.png)

*지식·온톨로지 (`1440×900`, 다크, EN): 타입 `5`(`+1 cand`), 술어 `4`, 엔티티 `15`, 엣지 `9`, 드리프트 `0.085`(임계치 `0.25`), `kg.db` 용량(`344.1 KiB / 256.00 MiB`), 위반 `0`건, 인라인 2단계 `Rollback` 확인이 적용된 Ring-16 스냅샷.*

![jeo-bot Web UI 브라우저·CUA 화면 다크 모드](./assets/ui-cua-gate-dark.png)

*브라우저·CUA (`1440×900`, 다크, EN): `DISABLED (Opt-in Required)` 기본 비활성 히어로(`cua.enabled = false`), 가드레일(`30/min · steps 16 · repeat 3`), `Receipt v2` 커버리지 `100%`(`2/2`), 최근 `opt_in BLOCKED` 거부 로그.*

<p align="center">
  <img src="./assets/ui-mobile-ko.png" alt="jeo-bot Web UI 모바일 반응형 한국어 다크 모드" width="320" />
</p>

*모바일 반응형 화면 (`390×844` @2x, 다크, KO): 가로 스크롤 없음, 슬라이드 드로어 내비게이션, 잘림 없는 `[1]`/`[2]`/`[3]` 승인 버튼 및 한국어 입력창(`이전 턴에서 이어감 #3`).*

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
| `POST /api/ui/bots/<slug>/reset-chat` | 해당 봇의 프로세스 로컬 UI 표시 기준선(`/new` 컷오프)을 갱신합니다(`state.db` v5 스키마 미변경). `X-Jeo-Csrf-Token` 필수. |
| `GET /api/ui/evolve/overview` | 자가진화 통합 스냅샷 조회(JEV 라우팅 추적, 벌크헤드/서킷 브레이커, RTK 절감, 유휴 P2 평가, 온톨로지 드리프트·Ring-16 스냅샷, `kg.db` vs `256 MiB`, `NeedsConfirm`/격리 스킬, CUA 게이트). `?bot=<slug>` 선택 지원. |
| `GET /api/ui/evolve/jev` | JEV 라우팅 결정, 벌크헤드/브레이커 상태, `Receipt v2` 감사 기록, RTK 압축 요약, 유휴 전용 P2 평가 카운터 조회. |
| `GET /api/ui/evolve/ontology` | 온톨로지 타입/술어/엔티티/엣지 수, 드리프트 비율, `drift_halted`, 불변성 위반, `kg.db` 용량 vs `256 MiB`, Ring-16 스냅샷 조회. |
| `GET /api/ui/evolve/skills` | `NeedsConfirm` 승격/은퇴 승인 카드(`content_sha256`, 린트 결과, 평가 지표, 유예 일수) 및 `.quarantine/` 목록 조회. |
| `GET /api/ui/evolve/cua` | 옵트인 CUA 게이트 상태(기본 `enabled = false`), `Receipt v2` 커버리지(`evaluated_count = 0`일 때 `null`), 최근 영수증 및 거부 로그 조회. `?bot=<slug>&limit=<n>` 선택 지원. |
| `POST /api/ui/evolve/ontology/rollback` | CSRF 보호 원자적 온톨로지 스냅샷 롤백(`{bot?, version}`, `version > 0`; `GET`은 `405`). SSE `evolve_update` 발행. |
| `POST /api/ui/evolve/skills/decision` | CSRF 보호 스킬 HITL 결정(`approve\|reject\|defer`). `owner_confirmed: true` 및 `expected_content_sha256` 필수, `jeo-bot-policy::skill_lifecycle_fsm` 및 `jeo-bot-kg` 경유. SSE `evolve_update` 발행. |
| `POST /api/ui/evolve/skills/restore` | CSRF 보호 `.quarantine/` 복원(`owner_confirmed: true` 및 `expected_content_sha256` 필수). SSE `evolve_update` 발행. |
| `GET /api/ui/agents` | 정제된 `LoginRouterSnapshot`(`?refresh=1` 선택) 조회 — `agy`/`claude`/`codex`/`jeo`(+ 확장 어댑터), `Discovered` vs `Catalog` vs 잠긴 모델, 마스킹된 Orca 계정 요약(원본 이메일 생략), `orca_selection_applies_to_direct_cli: false`, 안전한 CLI `login_hint` 명령 및 준비된 라우터 프로필 반환. |
| `GET /api/ui/providers` | 통합 OAuth + API/로컬 프로바이더 상태(`?refresh=1` 선택) 조회 — `oauth_providers`, `api_providers`(`has_stored_key`, `auth_source`, `api_key_env`, `default_model`, `base_url`, 키 원문 없음), 준비 개수, `router` 요약 반환. |
| `POST /api/ui/providers/configure` | CSRF 보호 API/로컬 프로바이더 설정(`provider`, `model`, `auth_source`, `0600` `credentials.json`에 저장되는 `api_key` 또는 `api_key_env`, SSRF 검증된 선택 `base_url`, `sync_router`). `api_key`를 절대 재노출하지 않습니다. |
| `POST /api/ui/providers/remove` | CSRF 보호 API/로컬 프로바이더 자격증명 제거(`sync_router: true` 시 관련 라우트 함께 제거). |
| `POST /api/ui/providers/select` | CSRF 보호 준비된 OAuth 또는 API/로컬 프로바이더·모델 선택(`bot` 지정 또는 기본 라우트 승격). 유효한 커스텀 모델 ID를 보존합니다. |
| `POST /api/ui/agents/refresh` | CSRF 보호 CLI 에이전트·공식 로그인 상태·탐색 모델 재점검. 대화형 TTY 로그인을 절대 실행하지 않습니다. |
| `POST /api/ui/agents/select` | CSRF 보호 Orca 계정 및/또는 기본 모델·역할(`chat\|coding\|both`) 선택을 엄격한 정책 검증과 함께 `router.json`에 반영. |
| `POST /api/ui/agents/sync-router` | CSRF 보호 비파괴 동기화로 로그인된 CLI 에이전트와 모델을 `router.json`(`default`, `coding` 프로필)에 추가. |
| `POST /api/ui/code` | CSRF 보호 코딩 에이전트 실행기(`bot`, `prompt`, 선택 `agent`, `model`, `workspace`, `thinking`, `dry_run`, `parent_task_id`). `validate_coding_workspace_path`, `ToolGate`, `Receipt v2`를 강제하고 클라이언트의 `confirm_owner`를 항상 무시하며, **모든** HTTP 출처 비드라이런 코딩 실행(`full` 봇 포함)에 HITL 승인(`NeedsConfirm` `[1]`/`[2]`/`[3]`)을 요구합니다(`full` 봇에 대한 HTTP `role=coding` 설정은 `403`으로 거부). 호스트 절대 워크스페이스 경로는 REST/SSE 응답 및 `bot_audit_events`에서 마스킹됩니다. |

`POST /api/ui/auth`를 제외한 모든 변경 `POST /api/ui/*` 경로는 `POST /api/ui/auth` 및 `GET /api/ui/state`가 반환하는 세션별 `X-Jeo-Csrf-Token` 헤더가 필수입니다(브라우저 저장소 미저장, JS 메모리에만 보관).

## SSE 실시간 스트림

`GET /api/ui/events`(선택적 `?bot=<slug>` 검증 쿼리로 `snapshot.evolve`와 `evolve_update`를 선택된 봇으로 스코핑; 잘못된 슬러그는 `400`, 미존재 봇은 `404`)는 브라우저의 지수 백오프 자동 재연결과 함께 실시간 서버 전송 이벤트를 제공합니다.

- 이벤트 종류: `snapshot`(`evolve` 포함), `task_update`, `needs_confirm`, `bot_update`, `evolve_update`(`bot` 포함), `ping`.
- SPA에서 봇을 전환하면 기존 `EventSource`를 닫고 `/api/ui/events?bot=<slug>`로 재연결하며, `payload.bot !== state.selectedBot`인 `evolve_update`는 무시합니다.
- 짧은 SQLite WAL 읽기만 수행하며(`state.db`/`kg.db` 핸들을 프레임 전송·대기 전에 즉시 해제) 스트리밍 중 락을 유지하지 않습니다.
- `evolve_update`를 포함한 모든 프레임 전송 전에 세션 유효성을 재확인하여 로그아웃 시 열린 쿠키 SSE 스트림이 즉시 종료됩니다.
- 논블로킹 연결 해제 감지로 닫힌 탭의 `MAX_SSE_CONNS` 슬롯을 즉시 반환합니다.

## 전용 자가진화 · JEV 뷰 (한/영, 다크/라이트)

각 제어 평면 메뉴는 좌측 사이드바(`3`–`6`)의 전용 전체 폭 뷰를 사용하며, `textContent` 전용 한/영 DOM, 네이티브 `<progress>` 미터 및 클릭으로 펼치는 축약 `SHA-256`/영수증 해시 배지를 제공합니다.
1. **스킬 승인 (`3`)**: 명시적 `owner_confirmed` 체크박스(`decision:<bot>:<skill>:<content_sha256>` / `restore:<bot>:<batch>:<content_sha256>` 키로 해시 변경 시 체크 자동 해제), `content_sha256` 및 디스크 해시 불일치 경고, 린트 검출, 시각 평가 바(`d3_stage2_preserved_bps`, `rubric_score_bps`, `comparative_delta_bps`, `passed`, `jev_receipt_sha256`), 격리 유예 일수, `can_approve_promote`/`can_approve_retire` 제어, 승인/거절/보류 버튼, `.quarantine/` 복원 카드 및 등록 스킬 테이블.
2. **지식·온톨로지 (`4`)**: `drift_halted` 경고 배너, KPI 카드(타입/술어/엔티티/엣지/드리프트 점수), `kg.db` `256 MiB`(`max_page_count = 65536`) `<progress>` 용량 바, 불변성 위반 내역 및 **인라인 2단계 롤백 확인**이 적용된 Ring-16 스냅샷 타임라인.
3. **JEV 라우팅·압축 (`5`)**: 상단에 **OAuth 및 API 프로바이더 · 모델** 패널을 통합 제공하며, **OAuth CLI 프로바이더**(`[OAuth]` 배지, `jeo-bot` 관리 계정 전환기[`applies_to_direct_cli: true`], 별도 Orca 호스트 선택기[`applies_to_direct_cli: false`], `프로바이더 새로고침`/`라우터 동기화`)와 **API · 로컬 프로바이더**(`openai`, `anthropic`, `gemini`, `openrouter`, `ollama` 카드: 추천/커스텀 모델 ID 입력, 저장된 API 키 `0600` 비밀번호 필드 또는 환경 변수 이름, SSRF 검증 기본 URL, `저장`/`봇에 적용`/`기본 라우트`/`제거`; API 키 원문 재노출 및 브라우저 저장소 저장 금지)를 지원합니다. 하단에 런타임 모드, RTK 절감, 벌크헤드·유휴 P2 평가, 서킷 브레이커, 최근 라우팅 결정 및 `Receipt v2` 감사 기록을 표시합니다.
4. **브라우저·CUA (`6`)**: 기본 비활성 옵트인 안전 히어로(`jeo-bot evolve cua-eval` 및 `/rpc` `cua.evaluate` 정책 게이트 연결; 외부 OS GUI 드라이버 미포함), 정직한 `Receipt v2` 커버리지(평가 0건 시 `0/0`), 허용/거부/`needs_confirm` KPI 카드, 가드레일 요약 및 최근 거부 기록.

### 동적 OAuth · API 모델 선택기 및 코딩 에이전트 입력기

- **모드 / 모델 선택기**: `GET /api/ui/providers`에서 동적으로 채워지며 라우터 프로필(`router:*`)과 함께 로그인된 CLI 모델을 **`OAuth 모델 [OAuth]`**(`agent:<kind>/<model>`) 그룹으로, 설정된 API/로컬 모델(기본 + 커스텀 + 추천)을 **`API · 로컬 모델 [API/로컬]`**(`pinned:<provider>/<model>`) 그룹으로 제공하고, 설정된 라우트 및 `Custom pinned…` 항목을 함께 제공합니다. 로그아웃된 에이전트는 잠금 상태로 표시되며 라이브 선택에서 제외됩니다. `opencode`는 검증된 읽기 전용/무셸 대화 플래그가 없어 **코딩 역할 전용**(`supports_chat: false`)입니다.
- **대화 ↔ 코딩 에이전트 역할 전환**: 입력기에서 **대화**(`POST /api/ui/tasks`)와 **코딩 에이전트**(`POST /api/ui/code`)를 전환하고 워크스페이스 경로와 `드라이런` 토글을 지정합니다. 드라이런은 명령 미리보기와 `Receipt v2` 해시를 인라인으로 표시하며, 쓰기 가능 실행은 정확한 `agent`, `model`, 마스킹된 워크스페이스가 표시된 `[1]`/`[2]`/`[3]` HITL 승인 카드를 SSE로 표시합니다.
- **CLI 프롬프트 전달 방식 (stdin vs argv)**: `claude`, `codex`, `pi`, `jeo chat`은 **stdin**으로 프롬프트를 전달하며, 비대화형 stdin을 지원하지 않는 CLI는 **argv**(`agy`는 `-p=<prompt>`, `jeo launch`, `gemini -p`, `opencode run -- <prompt>`)로 전달하므로 로컬 `ps` 노출 가능성을 고려해 argv 기반 CLI 프롬프트에는 비밀값을 넣지 마세요.

## `jeo-bot tui` 및 `state.db` v5 실시간 동기화

`jeo-bot ui`와 `jeo-bot tui`는 SQLite WAL `state.db`(`SCHEMA_VERSION = 5`, `tasks`/`task_events`/`options_json`; `kg.db` v1과 분리)를 공유하여 상태를 실시간 동기화합니다.

- **드라이런 격리 (`only_dry_run`)**: `--dry-run` 실행기는 `--dry-run`으로 저장된 작업만 수거하며 일반 대기 작업은 `queued` 상태로 남겨둡니다.
- **원자적 수거 및 임대**: 작업 claim과 lease는 SQLite `BEGIN IMMEDIATE` 트랜잭션 안에서 원자적으로 처리됩니다.
- **프로세스 범위 종료 및 주기적 고아 작업 복구**: `#![forbid(unsafe_code)]` 및 무의존성 제약으로 인해 `jeo-bot ui`는 별도 POSIX `SIGINT`/`SIGTERM` 시그널 핸들러를 설치하지 않습니다. 프로그래밍 방식의 정상 종료 시에만 현재 프로세스가 소유한 실행 중 작업을 drain하며, 갑작스러운 `Ctrl-C`/`SIGTERM`은 즉시 종료되고 실행 중인 `TaskExecutor`의 주기적 dead-PID/lease 만료 복구가 방치된 `running` 작업을 자동 정리합니다.
- **양방향 TUI 동기화**: 실행 중인 `jeo-bot tui`는 약 500 ms 주기로 `latest_task_event_id`를 짧은 SQLite WAL 읽기로 확인해 워터마크가 증가하면 태스크 목록과 `NeedsConfirm` 인박스를 자동 갱신하므로, Web UI에서 생성한 작업과 승인 요청이 수동 `/tasks` 없이 즉시 표시됩니다.
- 참고: UI에서 선택한 봇별 라우터 프로필 오버라이드와 `/new` `reset_after_task_id` 표시 기준선은 `state.db` v5에 저장되지 않는 프로세스 로컬 UI 상태입니다.

> 참고: `rattle/crates/task_fsm`과 미러링된 작업 상태·큐 상한은 정적 패리티 검사와 Rust 테스트로 검증되며, macOS `arm64` 환경에서는 `rattleCompilerExecuted: false`입니다.
