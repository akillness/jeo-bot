# `jeo-bot` 터미널 TUI 및 ThinkingLevel 가이드

`jeo-bot`(또는 `jeo-bot tui`)는 대화형 TTY에서 `ratatui` + `crossterm` 기반 전체 터미널 UI를 실행하며, 비-TTY 환경이나 `--plain` / `--no-tui` 옵션 지정 시 자동으로 향상된 plain REPL로 폴백합니다.

## 화면 구성

- **상단 상태 헤더**: 활성 `@bot`(오프라인 시 `[dry-run]`, `AgentRole::Coding` 활성 시 `[code]`), 실행 모드(`router:<profile>`, `agent:<kind>/<model>` 또는 `pinned:<provider>/<model>`), `think:<level>`(테두리에 출처 `session` / `bot` / `global` 표시), 실시간 작업 카운터(넓은 터미널 `RUN · CONFIRM · DONE`, 80열 터미널은 잘림 없는 압축 `R/C/D` 및 폭 제한 모드 표시), 메모리·토큰 절감 요약.
- **좌측 사이드바 (`Tasks & Inbox`)**: 스크롤 가능한 `#id` 작업 목록 — 스피너(`RUN`), 상태 배지(`QUEUE`, `RUN`, `CONFIRM`, `DONE`, `FAIL`, `CANC`), 폴백 배지(`↺<n>`), 잘린 제목 표시.
- **우측 메인 패널**: 연결된 응답 카드(`#id`, 제목, provider/model, 실효 `thinking_level`, `thinking_note`, 지연시간, 폴백 수), `NeedsConfirm` 작업용 번호형 확인 카드, 스크롤 가능한 프롬프트/응답 본문, 최근 실시간 단계·폴백 이벤트 로그.
- **하단 입력창**: UTF-8 / 한글 안전 비침범(non-clobbering) 입력 버퍼(백그라운드 이벤트가 입력 중인 텍스트를 덮어쓰지 않음) 및 `/` 슬래시 명령 힌트 팔레트.

## 단축키

| 키 | 동작 |
|---|---|
| `Ctrl+M` | 모델/프로필 선택 팝업 열기·닫기(`router:<profile>` vs `pinned:<provider>/<model>`). `Ctrl+M`이 Enter로 전달되는 레거시 터미널에서는 `/model`을 사용하세요. |
| `Ctrl+T` | `ThinkingLevel` 선택 팝업 열기·닫기(`auto`, `off`, `low`, `medium`, `high`, `max`). |
| `Tab` / `Shift+Tab` | `/` 명령 자동완성 또는 포커스 순환(`Input -> Sidebar -> Main`). |
| `Alt+1..9` | 사이드바 작업 #1..9 즉시 선택. |
| `Up` / `Down` | 작업 이동(`Sidebar`), 확인 선택지 이동(`NeedsConfirm` 상태), 본문 스크롤(`Main`). |
| `Enter` | 프롬프트/슬래시 명령 전송(`Input`), 팝업 항목 선택, 또는 선택된 `NeedsConfirm` 작업 확인. |
| `x` | 선택된 비종료 작업 취소(`Sidebar`). |
| `Esc` | 팝업 닫기 또는 `Input`으로 포커스 복귀. |
| `Ctrl+C` | 정상 종료(RAII 터미널 가드 + panic hook이 항상 raw mode와 커서를 복구). |

## 슬래시 명령

`/model`, `/mode`, `/agents [refresh]`, `/role [chat|coding]`, `/code <prompt>`, `/thinking`, `/profile`, `/tasks`, `/status`, `/confirm <id> <n>`, `/cancel <id>`, `/followup <id> <prompt>`, `/new`, `/bot [slug]`, `/help`, `/quit`.

- `/mode`는 `/model`의 별칭이며, `Ctrl+M` 선택기는 `router:<profile>`·직접 API 프리셋과 함께 로그인된 CLI 에이전트 모델(`agent:<kind>/<model>`, `[discovered]`/`[catalog]` 표시, 로그아웃 에이전트 제외)을 동적으로 포함합니다.
- `/agents [refresh]`는 설치·로그인된 CLI 에이전트와 사용 가능 모델 수를 요약하고 선택기를 즉시 동기화합니다. `/role [chat|coding]`은 일반 입력을 대화와 워크스페이스 코딩 실행 간에 전환하며, `/code <prompt>`는 코딩 작업을 즉시 제출합니다(1-based HITL 승인 적용).
- `/confirm <id> <n>`은 확인 카드와 동일한 **1-based** 번호를 사용하며, SQLite `BEGIN IMMEDIATE` 트랜잭션 아래 원자적으로 처리되어 오인 승인이나 중복 승인을 차단합니다.

## `ThinkingLevel` (3단계 우선순위 및 프로바이더 매핑)

우선순위(높은 순):

1. **세션/요청 재정의**: `--thinking <level>`, `/thinking <level>`, `Ctrl+T` (`session`).
2. **봇별 기본값**: `bot.json` `thinking`(`thinking_level` 별칭 허용) — `create`/`edit --thinking <level>` (`bot`). `edit --thinking ""`로 초기화.
3. **전역 기본값**: `router.json` `default_thinking` — `jeo-bot setup` 또는 `jeo-bot router init --thinking <level>` (`global`, 기본 `auto`).

| 프로바이더 | 매핑 |
|---|---|
| `claude-cli` | `low`/`medium`/`high`/`max` → `--effort <level>`(CLI가 거부하면 플래그 없이 재시도하고 실효 `auto` + `thinking_note` 보고); `off`는 `--effort`를 생략하고 실효 `auto` + `thinking_note` 보고(`claude-cli`는 사고 비활성화 미지원); `auto` 생략. |
| `anthropic` | `auto`는 `thinking`/`output_config` 모두 생략; `off`는 `thinking`을 생략하고 기본 비사고 모델에서는 실효 `off`, 기본 사고 모델(Opus 5+, Sonnet 5+, Haiku 5.5+, Fable 5+)에서는 실효 `auto` + `thinking_note` 보고; 명시적 `low`/`medium`/`high`/`max`는 최신 Claude 모델(4.6+, Opus 4.7+, Sonnet 5+ 등)에서 적응형 사고(`thinking: { type: "adaptive" }` + `output_config: { effort }`) 사용, 레거시 `budget_tokens`(`1024`/`4096`/`10240`/`24576`)는 구형 Claude 3.7 / 4.0–4.5 모델에만 사용. |
| `openai` | 추론 모델(`o1`, `o3`, `o4`, `gpt-5`(`gpt-5-chat` 제외), `codex-*`): `reasoning_effort`(`max`→`high` 클램프 및 안내), `max_completion_tokens`, `temperature` 생략; `off`는 생략하고 실효 `auto` + 안내. 일반 모델은 `reasoning_effort`를 생략하고 `low..max` 요청 시 실효 `off` + 안내. |
| `gemini` | `generationConfig.thinkingConfig.thinkingBudget`(`off=0`, `low=1024`, `medium=4096`, `high=8192`, `max=24576`, `thought: true` 파트 제외). |
| `ollama` | `/v1/chat/completions` 엔드포인트는 Ollama 네이티브 `/api/chat` `think` 토글을 지원하지 않으므로 `think` 필드를 보내지 않고 실효 `auto`를 보고합니다(`auto` 외 요청 시 `thinking_note` 포함). |
| `router` (`auto`) | `anthropic` 라우트는 `auto` 유지(최신 모델에 강제 `thinking` 페이로드 미첨부); 비-Anthropic 라우트는 `cheap`/`fast` → `low`; `balanced` → `medium`; `coding`/`reasoning` → `high`. |

## 헤드리스 명령 및 Plain 폴백

> **큐 실행 모델**: 헤드리스 `jeo-bot tasks submit`은 작업을 SQLite v5(`tasks`, `task_events`; `kg.db` v1은 별도 파일로 분리 저장) 큐에 적재만 하며 즉시 실행하지 않습니다. 적재된 작업은 `jeo-bot` / `jeo-bot tui`(또는 `TaskExecutor`를 구동하는 다른 프로세스)가 실행 중일 때 수거·처리됩니다. `--dry-run` TUI/실행기는 `--dry-run`이 저장된 작업만 수거하며 일반(라이브) 대기 작업은 `queued` 상태로 남겨둡니다. `--bot <name>`은 존재하는 봇을 요구합니다(없는 이름은 실행기를 띄우지 않고 오류로 종료). 저장된 `--dry-run` 플래그 및 실행 옵션은 라이브 실행기가 처리할 때도 그대로 유지됩니다.

```bash
jeo-bot --plain
jeo-bot tui --no-tui --bot secretary
jeo-bot tasks list [--bot <slug>] [--state <state>] [--json]
jeo-bot tasks submit <bot> <prompt...> [--thinking <level>] [--followup <id>] [--require-confirm] [--dry-run] [--json]
jeo-bot tasks show <id> [--events-limit <n>] [--json]
jeo-bot tasks confirm <id> <choice_1_based> [--json]
jeo-bot tasks cancel <id> [--reason <text>] [--json]
```

작업 상태 및 상한(`MAX_CONCURRENT_TASKS = 4`, `MAX_TASK_QUEUE_DEPTH = 64`, `MAX_TASK_TITLE_CHARS = 120`, `MAX_CONFIRM_OPTIONS = 6`)은 `rattle/crates/task_fsm`에 미러링되며 SQLite v5(`tasks`, `task_events`, 비밀 마스킹 적용, `jeo-bot ui`와 SSE로 실시간 동기화)에 저장됩니다.
