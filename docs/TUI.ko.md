# `JeoBts` 터미널 TUI 및 ThinkingLevel 가이드

`jbs`(또는 `jbs tui`)는 대화형 TTY에서 `ratatui` + `crossterm` 기반 전체 터미널 UI를 실행하며, 비-TTY 환경이나 `--plain` / `--no-tui` 옵션 지정 시 자동으로 향상된 plain REPL로 폴백합니다.

![터미널 화면의 JeoBts: 제오에게 생일 파티 계획을 부탁하고 답을 읽은 뒤 작업 목록으로 옮겨 갑니다](./assets/tui-workflow.gif)

## 화면 구성 (6개 뷰)

`jbs tui`에는 뷰가 여섯 개 있으며(`Alt+1..6`, `F1..F6` 또는 `/view <1..6|chat|activity|skills|memory|accounts|screen>`), 웹 페이지와 같은 데이터를 대부분 같은 이름으로 보여 줍니다. `/lang en|ko`를 입력하면 언어가 바로 바뀝니다. 짧은 알림 일부와 슬래시 명령 설명은 영어로 남습니다.

| 뷰 | 웹 페이지에서 볼 수 있는 곳 |
|---|---|
| 대화 | 대화 화면 |
| 활동 | **활동** |
| 스킬 | **설정**의 **스킬** |
| 기억 | **설정**의 **기억** |
| AI 계정 | **설정**의 **AI 계정**과 **JEV** |
| 화면 조작 | **설정**의 **화면 조작** |

여기서는 두 가지의 이름이 다릅니다. JEV의 방식은 관찰만, 의견만, 적용으로 나옵니다. 웹 페이지에서는 **지켜보기만**, **돕기**, **엄격하게**입니다. 질문에 대한 답은 영어로 나옵니다. 예를 들어 "Proceed as requested"는 **요청대로 진행**입니다. 번호는 같습니다.

팀, Slack · Discord 채널, 단체 대화, 휴대폰은 웹 페이지에서 설정하거나 `jbs team`, `jbs channel`, `jbs room`, `jbs mobile` 명령으로 설정합니다.

- **상단 상태 헤더 및 6-뷰 탭 바**: 활성 `@bot`(`[dry-run]` / `[code]`), 실행 모드, `think:<level>`, 실시간 작업 카운터, 탭 바(`[1] 대화  [2] 활동  [3] 스킬  [4] 기억  [5] AI 계정  [6] 화면 조작`). 카운터는 말로 표시됩니다(`작업 중`, `확인할 일`, `완료`, `실패`). 자리가 모자라면 기억의 크기가 먼저 빠지고, 그다음 `실패`가 빠지며, 그래도 모자라면 `R:`, `C:`, `D:`로 줄여 씁니다.
- **뷰 1: 대화 · 코딩 에이전트 (`Chat`)**: 이중 패널(작업 목록 + 응답/확인 카드), 마스킹된 워크스페이스(`redact_workspace_display`), 번호가 붙은 선택지를 보여 주는 확인 카드, UTF-8/한글 안전 입력창. 파일을 바꾸는 작업은 선택지가 세 개(진행, 읽기 전용으로 실행, 취소)이고, 그 밖의 작업은 두 개(진행, 취소)입니다. 방금 보낸 메시지가 선택되므로 답변이 여기에 바로 나타납니다. 새로 승인을 기다리는 카드도 저절로 나타납니다. 다만 이전 작업을 골라 두었거나, 글을 쓰고 있거나, 다른 카드나 선택 창이 열려 있으면 그대로 둡니다. 그때는 알림 줄에 카드를 여는 키가 표시됩니다.
- **뷰 2: 활동 (`Activity`)**: 필터 바(`f`: `전체 | 확인할 일 | 작업 중 | 완료`), 작업 목록, 상세 인스펙터, `x` 취소. `1`~`3` 키를 누르면 그 번호의 선택지로 바로 답하고, `Up`/`Down`으로 작업을 고릅니다. 이 뷰는 가장 새 작업에서 열립니다. 마지막 메시지를 보낸 뒤 여기서 다른 작업을 골랐다면 그 작업이 그대로 열립니다.
- **뷰 3: 스킬 (`Skills`)**: 확인할 스킬(이름, `시험 통과` 또는 `시험 실패`, 점수, 디스크의 파일이 다르면 경고)과 따로 빼 둔 스킬. `[a]` 승인, `[d]` 거절, `[u]` 복원(서버 `skill_lifecycle_fsm` / SHA-256 게이트 적용).
- **뷰 4: 기억 (`Memory`)**: 기억에 든 양, 변화 정도와 한도, 문제, 저장된 상태 `v1..vN`. 저장된 상태로 되돌리는 일은 **두 단계**로 합니다(`r`로 묻고 `y`로 확정, `n`·`Esc`로 취소).
- **뷰 5: AI 계정 (`AI accounts`)**: `[OAuth]` 태그가 붙은 7개 CLI 에이전트(상태 `연결됨`·`로그인 필요`·`설치 안 됨`, 마스킹된 활성 관리 계정, 모델 수, `Left`/`Right` 또는 `h`/`l` + `Enter` 계정 전환, `[r]` 새로고침, `[s]` 라우터 동기화)와 `[API]`/`[Local]` 태그가 붙은 7개 API·로컬 프로바이더(`openai`, `anthropic`, `gemini`, `openrouter`, `ollama`, `llama-cpp`, `vllm`. `auth_source`, 상태 `연결됨`·`아직 응답 없음`·`키 필요`·`설정 안 함`, 기본/커스텀 모델), `/login` 메뉴, `[c]`/`[e]`(API 행에서는 `[l]`도 가능) 프로바이더 설정 모달, `[t]` 실시간 연결 테스트, 그리고 그 아래에 JEV의 모드와 최근 답, RTK로 줄인 양, 최근 영수증을 표시합니다.
- **뷰 6: 화면 조작 (`Screen control`)**: 켜져 있는지, 한도, 허용·거절·먼저 물어본 횟수, 영수증이 있는 요청의 비율, 최근 기록.
- **개인정보 마스킹 패리티**: 모든 작업 결과, 오류, 워크스페이스, 계정 라벨, 감사 행은 ANSI/BiDi 제거, 비밀 마스킹, 이메일 마스킹(`a***@example.test`), 호스트 경로 축약(`~/...` / `.../<basename>`)을 거쳐 렌더링됩니다.

## 단축키

| 키 | 동작 |
|---|---|
| `Ctrl+M` | 모델/프로필 선택 팝업 열기·닫기(`router:<profile>` vs `pinned:<provider>/<model>`). `Ctrl+M`이 Enter로 전달되는 레거시 터미널에서는 `/model`을 사용하세요. |
| `Ctrl+T` | `ThinkingLevel` 선택 팝업 열기·닫기(`auto`, `off`, `low`, `medium`, `high`, `max`). |
| `Tab` / `Shift+Tab` | `/` 명령 자동완성 또는 포커스 순환(`Input -> Sidebar -> Main`). |
| `Alt+1..6` / `F1..F6` | 6개 뷰(`대화`, `활동`, `스킬`, `기억`, `AI 계정`, `화면 조작`) 즉시 전환. |
| `Ctrl+B` | 일시정지되지 않은 봇 순환 전환. |
| `Alt+7..9` | 사이드바의 7~9번째 작업 즉시 선택. |
| `Up` / `Down` | 작업 이동(`Sidebar`), 확인 선택지 이동(뷰 1의 `Main` 또는 빈 `Input`에서 `NeedsConfirm` 작업), 본문 스크롤(뷰 1의 `Main`). |
| `PageUp` / `PageDown` | 뷰 1과 2: 본문 스크롤. 입력하는 중에도 됩니다(`Main`, `Input`). 긴 확인 질문이 열려 있으면 질문만 스크롤되고 선택지는 그대로 보입니다. |
| `Enter` | 프롬프트/슬래시 명령 전송(`Input`), 팝업 항목 선택, 또는 선택된 `NeedsConfirm` 작업 확인(뷰 1의 `Main` 또는 빈 `Input`). |
| `1`~`3` | 뷰 2: 그 번호의 선택지로 답하기(`Main`). |
| `x` | 선택된 비종료 작업 취소(`Sidebar` 또는 뷰 2의 `Main`). |
| `Esc` | 팝업 닫기 또는 `Input`으로 포커스 복귀. |
| `Ctrl+C` | 정상 종료(RAII 터미널 가드 + panic hook이 항상 raw mode와 커서를 복구). |

## 슬래시 명령

`/login [provider]`, `/api [provider]`, `/logout <agent|provider>`, `/provider [list|refresh|config <p>|set <p> ...|unset <p>|test <p>|select <p> [m]]`, `/model`, `/mode`, `/view <1..6|chat|activity|skills|memory|accounts|screen>`, `/lang <en|ko>`, `/workspace <dir>`, `/dry-run [on|off]`, `/account [list|select <agent> <acct>]`, `/skill <approve|reject|restore> <name>`, `/ontology <rollback <ver>|confirm|cancel>`, `/sync`, `/cua`, `/agents [refresh]`, `/role [chat|coding]`, `/code <prompt>`, `/thinking`, `/profile`, `/tasks`, `/status`, `/confirm <id> <n>`, `/cancel <id>`, `/team [approve|cancel|<part> done|retry|stop]`, `/followup <id> <prompt>`, `/new`, `/bot [slug]`, `/help`, `/quit`.

- `/mode`는 `/model`의 별칭이며, `Ctrl+M` 선택기는 `router:<profile>`과 함께 로그인된 OAuth 모델(`agent:<kind>/<model>`, `[OAuth]` 태그) 및 설정된 API/로컬 프로바이더 모델(`pinned:<provider>/<model>`, `[API]`/`[Local]` 태그, 커스텀 모델 ID 포함)을 동적으로 포함합니다.
- `/login [provider]`는 통합 `LoginMenu` 모달을 열거나 특정 OAuth CLI 에이전트·API/로컬 프로바이더 로그인을 실행합니다(`gemini`는 Gemini API 설정, `gemini-cli`는 CLI OAuth). `/api [provider]`는 마스킹된 `*` API 키 입력, `Ctrl+S` 저장, `llama-cpp`/`vllm`용 인증 모드 전환(`local`/`stored_key`/`env_var`), 기본 URL, 실시간 테스트를 지원하는 `ProviderConfig` 모달을 엽니다(슬래시 줄의 비밀 플래그는 거부). `/logout <agent|provider>`는 OAuth 에이전트 로그아웃 또는 저장된 API/로컬 프로바이더 항목 제거를 수행합니다.
- `/provider [list|refresh|config <p>|set <p> ...|unset <p>|test <p>|select <p> [m]]`는 뷰 5를 열어 OAuth·API/로컬 상태를 함께 조회하거나 설정 모달 열기·연결 테스트·자격증명 제거·프로바이더/모델 전환을 터미널을 떠나지 않고 수행합니다(plain REPL 지원, `/model <provider>` 단일 토큰 전환 포함).
- `/agents [refresh]`는 설치·로그인된 CLI 에이전트와 사용 가능 모델 수를 요약하고 선택기를 즉시 동기화합니다. `/role [chat|coding]`은 일반 입력을 대화와 워크스페이스 코딩 실행 간에 전환하며, `/code <prompt>`는 코딩 작업을 즉시 제출합니다(1-based HITL 승인 적용).
- `/confirm <id> <n>`은 확인 카드와 동일한 **1-based** 번호를 사용하며, SQLite `BEGIN IMMEDIATE` 트랜잭션 아래 원자적으로 처리되어 오인 승인이나 중복 승인을 차단합니다.

## 팀과 함께 일하기

[봇 팀](./TEAM.ko.md)이 켜져 있으면 대표 봇에게 일반 메시지를 보낼 때 팀 실행이 시작될 수 있습니다. 모델, 계정, 에이전트, 워크스페이스를 고정한 메시지와 `/followup` 메시지에는 대표 봇이 혼자 답합니다.

**터미널 UI에서**

- 알림 줄에 "팀이 일을 시작했습니다"와 실행 번호가 표시됩니다. 각 부분은 사이드바에 작업으로 나타납니다.
- 파일을 바꾸는 부분은 다른 작업과 마찬가지로 사용자 승인을 기다립니다. 알림 줄에 `/confirm 7 <n>`처럼 입력할 명령이 표시되고, 선택지는 그 작업의 카드에 나옵니다. 이 알림은 다음 알림으로 바뀔 수 있지만, 헤더의 카운터(`확인할 일` 또는 `C:`)는 답할 때까지 남아 있습니다.
- 작업이 끝나면 알림 줄에 `팀이 일을 마쳤습니다: 답변은 #<task>에 있습니다`라고 표시됩니다. 다른 일을 하고 있지 않으면 답변이 저절로 나타나고, 그렇지 않으면 그 작업을 선택해 읽을 수 있습니다. 모든 작업에서 답변이 먼저 나오고 프롬프트는 그 아래에 있습니다. 글을 입력하는 중에도 `PageUp`과 `PageDown`으로 스크롤할 수 있습니다.
- `/team`을 입력하면 진행 중인 모든 실행이 본문에 나타납니다. 답을 기다리는 일, 입력할 명령어, 각 부분의 상태를 볼 수 있습니다. 파일을 바꾸는 부분을 맡을 봇이 없으면 그 이유도 나옵니다. 웹 페이지나 `jbs team run`으로 시작한 실행도 함께 보입니다. `PageUp`과 `PageDown`으로 스크롤하고, 다른 작업을 고르면 닫힙니다.
- `/team approve`는 계획을 시작하고, `/team <part> done|retry|stop`은 한 부분에 대한 질문에 답하며, `/team cancel`은 실행을 멈춥니다. 여러 실행이 열려 있으면 실행 번호를 먼저 적습니다. 예: `/team <run> cancel`

**일반 텍스트 대화에서** (`jbs --plain` 또는 `jbs chat`)

| 명령어 | 동작 |
|---|---|
| `/team` | 진행 중인 팀 실행을 다시 보여 주고 계속 따라갑니다 |
| `/team approve` | 승인을 기다리는 계획을 시작합니다 |
| `/team <part> done\|retry\|stop` | 한 부분에 대한 질문에 답합니다 |
| `/team cancel` | 실행을 멈춥니다 |
| `/confirm <id> <n>` | 파일을 바꾸는 부분을 승인합니다 |

이 대화에서 여러 실행이 진행 중이면 `/team`이 목록을 보여 줍니다. 하나를 고르려면 실행 번호나 id를 먼저 씁니다. `/team 2`는 2번 실행을 보여 주고, `/team 2 approve`는 그 계획을 시작합니다. 대화에 나오는 질문에는 입력할 명령이 그대로 들어 있습니다.

실행이 끝나면 답변이 출력됩니다. 그 전에 대화를 닫아도 실행은 그대로 유지되며, JeoBts가 다시 실행될 때 이어서 진행됩니다. `@<bot>`으로 시작하는 메시지는 팀을 거치지 않고 그 봇에게 바로 전달됩니다.

## `ThinkingLevel` (3단계 우선순위 및 프로바이더 매핑)

우선순위(높은 순):

1. **세션/요청 재정의**: `--thinking <level>`, `/thinking <level>`, `Ctrl+T` (`session`).
2. **봇별 기본값**: `bot.json` `thinking`(`thinking_level` 별칭 허용): `create`/`edit --thinking <level>` (`bot`). `edit --thinking ""`로 초기화.
3. **전역 기본값**: `router.json` `default_thinking`: `jbs setup` 또는 `jbs router init --thinking <level>` (`global`, 기본 `auto`).

| 프로바이더 | 매핑 |
|---|---|
| `claude-cli` | `low`/`medium`/`high`/`max` → `--effort <level>`(CLI가 거부하면 플래그 없이 재시도하고 실효 `auto` + `thinking_note` 보고); `off`는 `--effort`를 생략하고 실효 `auto` + `thinking_note` 보고(`claude-cli`는 사고 비활성화 미지원); `auto` 생략. |
| `anthropic` | `auto`는 `thinking`/`output_config` 모두 생략; `off`는 `thinking`을 생략하고 기본 비사고 모델에서는 실효 `off`, 기본 사고 모델(Opus 5+, Sonnet 5+, Haiku 5.5+, Fable 5+)에서는 실효 `auto` + `thinking_note` 보고; 명시적 `low`/`medium`/`high`/`max`는 최신 Claude 모델(4.6+, Opus 4.7+, Sonnet 5+ 등)에서 적응형 사고(`thinking: { type: "adaptive" }` + `output_config: { effort }`) 사용, 레거시 `budget_tokens`(`1024`/`4096`/`10240`/`24576`)는 구형 Claude 3.7 / 4.0–4.5 모델에만 사용. |
| `openai` | 추론 모델(`o1`, `o3`, `o4`, `gpt-5`(`gpt-5-chat` 제외), `codex-*`): `reasoning_effort`(`max`→`high` 클램프 및 안내), `max_completion_tokens`, `temperature` 생략; `off`는 생략하고 실효 `auto` + 안내. 일반 모델은 `reasoning_effort`를 생략하고 `low..max` 요청 시 실효 `off` + 안내. |
| `gemini` | `generationConfig.thinkingConfig.thinkingBudget`(`off=0`, `low=1024`, `medium=4096`, `high=8192`, `max=24576`, `thought: true` 파트 제외). |
| `ollama` | `/v1/chat/completions` 엔드포인트는 Ollama 네이티브 `/api/chat` `think` 토글을 지원하지 않으므로 `think` 필드를 보내지 않고 실효 `auto`를 보고합니다(`auto` 외 요청 시 `thinking_note` 포함). |
| `llama-cpp` / `vllm` | 선택적 `Authorization: Bearer` 헤더와 `content`가 비어 있을 때의 `reasoning_content`/`reasoning` 폴백을 지원하는 `/v1/chat/completions` 호출을 사용하며, 서버/모델 기본 사고 설정을 사용하고 실효 `auto`를 보고합니다(`auto` 외 요청 시 `thinking_note` 포함). |
| `router` (`auto`) | `anthropic` 라우트는 `auto` 유지(최신 모델에 강제 `thinking` 페이로드 미첨부); 비-Anthropic 라우트는 `cheap`/`fast` → `low`; `balanced` → `medium`; `coding`/`reasoning` → `high`. |

## 헤드리스 명령 및 Plain 폴백

> **큐 실행 모델**: 헤드리스 `jbs tasks submit`은 작업을 SQLite v11(`tasks`, `task_events`; `kg.db` v1은 별도 파일로 분리 저장) 큐에 적재만 하며 즉시 실행하지 않습니다. 적재된 작업은 `jbs` / `jbs tui`(또는 `TaskExecutor`를 구동하는 다른 프로세스)가 실행 중일 때 수거·처리됩니다. `--dry-run` TUI/실행기는 `--dry-run`이 저장된 작업만 수거하며 일반(라이브) 대기 작업은 `queued` 상태로 남겨둡니다. `--bot <name>`은 존재하는 봇을 요구합니다(없는 이름은 실행기를 띄우지 않고 오류로 종료). 저장된 `--dry-run` 플래그 및 실행 옵션은 라이브 실행기가 처리할 때도 그대로 유지됩니다.

```bash
jbs --plain
jbs tui --no-tui --bot secretary
jbs tasks list [--bot <slug>] [--state <state>] [--json]
jbs tasks submit <bot> <prompt...> [--thinking <level>] [--followup <id>] [--require-confirm] [--dry-run] [--json]
jbs tasks show <id> [--events-limit <n>] [--json]
jbs tasks confirm <id> <choice_1_based> [--json]
jbs tasks cancel <id> [--reason <text>] [--json]
```

작업 상태 및 상한(`MAX_CONCURRENT_TASKS = 4`, `MAX_TASK_QUEUE_DEPTH = 64`, `MAX_TASK_TITLE_CHARS = 120`, `MAX_CONFIRM_OPTIONS = 6`)은 `rattle/crates/task_fsm`에 미러링되며 SQLite v11(`tasks`, `task_events`, 비밀 마스킹 적용, `jbs ui`와 SSE로 실시간 동기화)에 저장됩니다.
