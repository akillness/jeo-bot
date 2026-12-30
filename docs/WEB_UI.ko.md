# `JeoBts` 내장 웹 UI 가이드

[English](./WEB_UI.md) · [한국어](./WEB_UI.ko.md)

`jbs ui`는 빌드 단계 없는 웹 대시보드를 `JeoBts` 바이너리에 내장하여 제공합니다(외부 CDN·외부 폰트·Node 빌드 없음). 이 컴퓨터에서 오는 접속만 받습니다. `jbs tui` 및 `jbs tasks`와 동일한 SQLite WAL `state.db`(`SCHEMA_VERSION = 11`, `kg.db` v1과 분리)를 공유합니다.

> **`0.0.4`에서 새로 바뀐 점**: [팀 화면](#팀-화면), [봇 그림과 봇 편집기](#봇-그림과-봇-편집기), 연결 코드와 앱 설치를 지원하는 [기기와 호스팅](#기기와-호스팅)이 추가되었습니다. 언어와 첫 봇은 이제 자동으로 정해집니다. `state.db`는 처음 시작할 때 자동으로 새 버전으로 바뀝니다.

## 빠른 시작

```bash
# 기본 루프백 바인드(127.0.0.1:4789) 및 시작 시 CSPRNG 토큰 출력
jbs ui

# 특정 봇 고정 및 환경 변수 토큰 지정
jbs ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# 다시 시작해도 같은 토큰 사용(파일이 없으면 새로 만듦)
jbs ui --token-file ~/.jeo-bot/daemon.token

# 오프라인 드라이런 모드 또는 TaskExecutor 없는 조회 전용 대시보드
jbs ui --dry-run
jbs ui --no-executor

# 데몬/프록시(기본 127.0.0.1:7878)에서 백그라운드 TaskExecutor 없이 동일한 대시보드 활성화
jbs serve --ui
```

CLI 형식:

```bash
jbs ui [--bot <slug>] [--host 127.0.0.1] [--port 4789] [--token-env <VAR> | --token-file <path>]
  [--public-origin https://<host>] [--dry-run] [--no-executor] [--allow-non-loopback] [--rate-limit <n>]
```

- 존재하지 않는 명시적 `--bot <slug>`는 소켓 바인드 및 `TaskExecutor` 기동 전에 깔끔하게 오류로 종료됩니다.
- Web UI를 백그라운드에서 계속 실행하고 휴대폰에서 여는 방법은 [HOSTING.ko.md](./HOSTING.ko.md)를 참고하세요.
- `--token-file`에는 본인만 읽을 수 있는 파일이 필요합니다(`chmod 600`). `--token-env`와 `--token-file` 중 하나만 사용하세요.
- 기본 바인드는 `127.0.0.1:4789`입니다. 비-루프백 바인드는 `--allow-non-loopback`과 `--token-env <VAR>` 또는 `--token-file <path>`를 통한 명시적 토큰(`32`자 이상)을 **모두** 지정하지 않으면 fail-closed로 거부됩니다. 다른 기기에서 쓰려면 `--public-origin`과 터널을 사용하는 편이 낫습니다.
- 터널 없는 비-루프백 바인드는 TLS 리버스 프록시 뒤에서 사용하지 않으면 베어러 토큰과 `jeo_ui_session` 쿠키(`Secure` 미설정 HTTP)가 평문으로 전송되며, 정확한 리터럴 `Host`/`Origin` 일치를 fail-closed로 검증합니다.
- `jbs serve --ui`는 백그라운드 `TaskExecutor`를 띄우지 않고 `serve`(기본 `http://127.0.0.1:7878/`, 단독 `jbs ui`는 `http://127.0.0.1:4789/`)에 동일한 내장 대시보드를 제공하며 동일한 토큰 검증 규칙(루프백 `16`자 / 비-루프백 `32`자 이상, 공백·제어문자 금지)을 적용합니다.
- macOS와 Linux에서는 `Ctrl+C`를 누르면 `jbs ui`가 순서대로 종료됩니다. 처리 중인 요청을 최대 10초 기다리고, 실행 중인 작업을 최대 10초 더 기다립니다. `Ctrl+C`를 한 번 더 누르면 즉시 끝납니다. Windows에서는 항상 즉시 끝납니다.

## 언어, 화면 모양, 첫 봇

- **언어:** 브라우저가 한국어로 설정되어 있으면 화면이 한국어로 시작하고, 그렇지 않으면 영어로 시작합니다. `KO` / `EN` 버튼으로 바꿀 수 있으며, 브라우저가 선택한 언어를 기억합니다.
- **화면 모양:** 사이드바 아래쪽에서 `라이트`, `다크`, `자동` 중 하나와 `프레임`, `컴팩트` 중 하나를 고를 수 있습니다.
- **첫 봇:** `--bot`으로 지정한 봇으로 화면이 열립니다. 지정하지 않으면 팀의 대표 봇이 열리고, 팀이 없으면 첫 번째 봇이 열립니다. 대표 봇은 목록 맨 위에 나오며 "대표 봇" 라벨이 붙습니다.
- **시작하기:** 첫 화면에 세 단계가 나옵니다. AI 연결하기, 기본 봇 추가하기, 제오에게 말 걸기입니다. 단계마다 해당 화면으로 가는 버튼이 있고, 끝내면 체크 표시가 생깁니다. 기본 봇 대신 직접 만든 봇이 있어도 되며, 마지막 단계는 실제 답변을 받아야 끝납니다. 세 단계를 모두 끝내거나 **이 안내 숨기기**를 누르면 사라지고, 브라우저가 이를 기억합니다. 연결한 기기에는 나오지 않습니다.

## 레이아웃 및 내비게이션

대시보드는 **Orca 기반 밝은 라이트 퍼스트 프레임 셸**(기본 `라이트` + `프레임`; 사이드바 하단에서 `라이트`/`다크`/`자동` 및 `프레임`/`컴팩트` 전환, `272px` 프레임 / `248px` 컴팩트 좌측 사이드바, `< 1024px` 슬라이드 드로어, `<= 768px` 고정 **5탭 모바일 하단 내비게이션**, `54px` 상단 바 및 우측 슬라이드 **작업 상세 인스펙터** 드로어)로 구성됩니다.

- **봇 스위처 및 활성 세션**: 인터랙티브 봇 카드(`+ 봇`, `D`/`S` 채널 배지, 일시정지 배지, 승인 대기 점) 및 **활성 세션** 빠른 전환 목록(1클릭으로 직접/Discord/Slack/멀티봇 룸 세션 즉시 이동).
- **그룹별 기능 메뉴** ([키보드 단축키](#키보드-단축키) 참고):
  - *오케스트레이터*: **세션 · 오케스트레이터** (`1`), **Discord · Slack** (`2`), **대화 · 룸** (`3`), **작업 · 확인함** (`4`), **팀** (`9`)
  - *자가진화 · JEV*: **프로바이더 · JEV** (`5`), **스킬 승인** (`6`), **지식 · 온톨로지** (`7`), **브라우저 · CUA** (`8`)
- **모바일 우선 (`<= 768px`)**: 하단 내비게이션(`세션`, `채널`, `대화`, `작업`, `더보기`; **팀**과 **프로바이더 · JEV**는 `더보기` 안에 있음), 탭 가능한 `@bot` 상단 배지, `16px` 입력/선택기(iOS 줌 방지), `44px` 터치 영역, `env(safe-area-inset-*)` 여백, 단일 스크롤 대화 스레드 및 접이식 입력 `옵션` 토글.
- **상단 바**: 모바일 메뉴 버튼, 현재 뷰 제목 및 봇/사고 배지, 전역 **승인 대기(Needs you)** 바로가기 배지, 실시간 SSE 상태 배지, 새로고침.
- **보안 및 UX 개선**:
  - `NeedsConfirm` 버튼은 CLI `tasks confirm <id> 1` 및 TUI `/confirm`과 일치하는 **1부터 시작하는 라벨(`[1]`, `[2]`, `[3]`)**을 표시합니다(REST `POST /api/ui/tasks/<id>/confirm`의 `choice_index`는 기존과 동일하게 0-based). 질문과 선택지는 화면 언어로 표시됩니다. 작업의 `confirm_card`에는 질문에 필요한 정보(종류, 봇, 에이전트, 모델, 폴더, 채널이나 다른 봇이 쓴 글 포함 여부)가 영어 원문인 `confirm_question`과 함께 들어 있습니다.
  - 대화 입력창은 최근 완료된 턴(또는 명시적 **이어가기** 대상)의 `parent_task_id`를 자동 연결합니다(`×` 또는 `/new 초기화`로 해제). Discord나 Slack 채널에서 온 작업은 **이어가기**를 직접 고를 때만 연결합니다.
  - 온톨로지 스냅샷 **롤백**은 오클릭 방지를 위해 인라인 2단계 확인 후에만 전송됩니다.
  - 인라인 SVG 아이콘은 `document.createElementNS("http://www.w3.org/2000/svg", ...)`로 안전하게 생성하며 `innerHTML`·인라인 `<style>` 없이 네이티브 `<progress>` 미터를 사용합니다.

### 키보드 단축키

| 키 | 기능 |
|---|---|
| `1` | 세션 · 오케스트레이터 |
| `2` | Discord · Slack |
| `3` | 대화 · 룸 |
| `4` | 작업 · 확인함 |
| `5` | 프로바이더 · JEV |
| `6` | 스킬 승인 |
| `7` | 지식 · 온톨로지 |
| `8` | 브라우저 · CUA |
| `9` | 팀 |
| `Esc` | 열려 있는 질문, 작업 상세 인스펙터, 사이드 패널, 봇 편집기를 닫습니다 |
| `Enter` | 메시지를 보냅니다 |
| `Shift+Enter` | 메시지에서 줄을 바꿉니다 |

입력 칸에 글을 쓰고 있거나 `Ctrl`, `Alt`, `Cmd`, `Shift` 키를 누르고 있을 때, 또는 사이드 패널이나 작업 상세 인스펙터, 봇 편집기가 열려 있을 때는 숫자 키가 동작하지 않습니다.

## 팀 화면

팀은 **대표 봇** 하나와 여러 다른 봇으로 이루어집니다. 사용자는 대표 봇과 대화합니다. 대표 봇은 요청의 각 부분을 가장 잘 맞는 봇에게 맡기고, 결과를 모아 하나의 답변으로 작성합니다. 사이드바에서 **팀**을 누르거나 `9`를 누르면 이 화면이 열립니다. 주요 설정은 터미널에서 `jbs team ...` 명령으로도 사용할 수 있습니다. 팀이 어떻게 동작하는지는 [TEAM.ko.md](./TEAM.ko.md)에서 설명합니다.

![팀 화면: 설정과 팀원이 보이고, 미리 보기에서 고객 답장을 톡이 맡는다고 나오는 모습](./assets/ui-team-settings.gif)

*팀 화면입니다(영어 화면). **누가 맡을지 보기**는 아무것도 실행하지 않습니다.*

바꾼 설정은 **저장**을 눌러야 적용됩니다. **변경 취소**를 누르면 저장된 설정으로 돌아갑니다. 그사이에 다른 곳에서 팀을 저장했더라도 수정한 내용은 화면에 그대로 남으므로, 확인한 뒤 다시 저장할 수 있습니다.

### 팀 시작하기

1. 아직 팀이 없다면 원하는 **기본 봇**에 체크하고 **고른 봇 추가**를 누르세요. 저장을 누르지 않아도 고른 봇이 바로 읽기 전용으로 만들어집니다. 제오는 팀을 이끌고, 누비는 조사, 달칵은 코드, 꼼은 검토, 톡은 메시지, 재깍은 일정, 메모는 기록, 픽셀은 디자인을 맡습니다. 보통 봇과 같아서 나중에 모두 바꿀 수 있습니다. **내 봇 추가**를 쓸 수도 있습니다.
2. **대표 봇**을 확인하세요.
3. **팀 사용**을 켜고 **저장**을 누르세요. 이 과정을 마치기 전까지는 팀이 꺼져 있습니다.
4. **미리 보기**에 요청을 적고 **누가 맡을지 보기**를 누르세요.
5. **대화 · 룸**으로 가서 대표 봇을 선택한 뒤 평소처럼 입력하세요. 간단한 질문은 대표 봇이 맡습니다. 여러 작업이 필요한 요청이나 다른 봇에 잘 맞는 요청은 팀으로 넘어갑니다.

메시지에 특별한 설정을 골랐을 때는 대표 봇이 혼자 답합니다. 특정 모델, **코딩 에이전트**, **승인 요청 포함**을 선택했거나 **이어가기**로 이전 답변을 이어서 보낸 경우입니다. 다른 봇에게 보낸 메시지는 팀으로 넘어가지 않습니다.

### 주요 설정

| 설정 | 처음 값 | 설명 |
|---|---|---|
| 팀 사용 | 꺼짐 | 켜짐: 대표 봇이 다른 봇을 부를 수 있습니다. 꺼짐: 모든 봇이 혼자 답합니다. 이 설정을 끄고 저장하면 진행 중인 실행이 모두 취소됩니다. |
| 대표 봇 | 없음, 기본 봇을 추가하면 제오 | 사용자가 대화하는 봇입니다. 작업을 계획하고 최종 답변을 작성합니다. 대표 봇이 일시정지되어 있으면 팀이 아무 작업도 시작할 수 없습니다. |
| 채팅 중에도 대표 봇이 팀을 부르기 | 켜짐 | 꺼짐: 이 화면이나 터미널에서 직접 시작할 때만 팀이 동작합니다. |
| 봇을 고를 때 JEV 참고하기 | 켜짐 | JEV는 이 컴퓨터에서 실행됩니다. 온라인 모델을 쓰도록 설정했다면 요청이 그쪽으로 전송됩니다. JEV의 답변이 없으면 단어 규칙으로 결정합니다. |
| 먼저 물어볼 때 | 파일을 바꾸기 전에만 | 팀이 언제 사용자 승인을 기다릴지 정합니다. 다른 선택지로는 "계획을 시작할 때마다"와 "단계를 시작할 때마다"가 있습니다. 파일을 바꿀 때는 항상 사용자 승인이 필요합니다. |

### 팀원

팀원마다 그림과 상태가 담긴 카드가 있습니다. 예를 들어 준비됨, 작업 중, 쉬는 중, 일시정지됨, 로그인 필요 같은 상태가 표시됩니다. 한 팀에는 팀원을 최대 16명까지 둘 수 있습니다.

| 설정 | 처음 값 | 설명 |
|---|---|---|
| 일 받기 | 켜짐 | 꺼짐: 봇이 팀에 남아 있지만 아무 일도 받지 않습니다. |
| 파일 변경 허용 | 꺼짐 | 이 봇이 파일을 바꾸는 부분을 맡을 수 있습니다. 그런 부분은 시작하기 전에 매번 사용자가 승인합니다. 봇이 읽기 전용이거나, 프로젝트 폴더가 정해지지 않았거나 더는 찾을 수 없으면 봇 편집기가 해당 항목에서 열립니다. 이 설정은 JeoBts가 실행 중인 컴퓨터에서만 할 수 있습니다. 기본 봇은 두 가지가 모두 필요합니다. [TEAM.ko.md](./TEAM.ko.md#파일을-바꾸기-전에)를 참고하세요. |
| 잘하는 일 | 설명을 바탕으로 추천 | 요청에 들어 있을 때 이 봇으로 연결되는 단어입니다. 단어를 입력하고 `Enter`를 누르세요. 최대 32개까지 등록할 수 있습니다. |
| 맡은 일 | 비어 있음 | 봇의 역할을 짧게 적은 이름입니다. |
| 이럴 때 맡기기, 이럴 때는 맡기지 않기 | 비어 있음 | 각각 한 문장씩 적습니다. 대표 봇이 계획을 세우는 데 도움이 됩니다. |
| 우선순위 (0~10) | 5 | 두 봇이 똑같이 잘 맞을 때 숫자가 높은 봇이 선택됩니다. |
| 동시에 맡는 작업 수 (1~3) | 1 | 한 번에 처리하는 부분 작업 수입니다. |

**봇 편집**을 누르면 [봇 편집기](#봇-그림과-봇-편집기)가 열립니다. **팀에서 빼기**는 봇을 팀에서 빼기만 하고 삭제하지는 않습니다.

### 미리 보기

- **누가 맡을지 보기**는 어떤 봇이 요청을 맡게 될지와 그 이유를 보여 줍니다. 실제로 실행되지는 않으며, 아직 저장하지 않은 설정도 반영됩니다. "모든 봇 비교"에서는 다른 봇들도 볼 수 있습니다.
- **팀으로 실행**은 저장된 설정으로 실제 작업을 시작합니다. 팀이 켜져 있어야 합니다.

### 실행 기록

실행은 팀이 처리하는 요청 하나를 뜻합니다. 같은 카드가 대표 봇과의 대화에도 나타납니다.

- 카드에는 요청, JEV, 규칙, 그룹, 봇, 부분, 답변 단계가 표시됩니다. "부분"은 끝난 부분의 수이며, 결과를 검사했다는 뜻이 아닙니다. JEV 아래에 "묻지 않음"이라고 나오면 JEV가 관여하지 않았다는 뜻입니다.
- **확인 필요**와 **이 계획 시작**: 계획을 살펴본 뒤 시작하거나 **작업 취소**를 선택하세요.
- **승인 필요**: 부분 작업 중 하나가 파일을 바꾸려고 합니다. **질문 보기**를 선택해 봇에게 전달될 내용을 읽은 뒤 승인하거나 거절하세요.
- **답변 필요**: 부분 작업이 잘 끝났는지 불확실하고 파일이 바뀌었을 수도 있거나, 지금 파일을 바꿀 수 있는 봇이 없는 상태입니다. 파일을 확인한 뒤 **잘 끝났음**, **다시 시도**, **그대로 두기** 중에서 선택하세요.
- **맡았어야 할 봇**: 어느 봇이 맡는 게 맞았는지 JeoBts에 알려 줍니다. 실행 내용은 바뀌지 않습니다. 이 내용은 "봇을 얼마나 잘 골랐는지" 통계에 반영됩니다.

이 화면에는 진행 중인 실행과 최근 실행이 표시됩니다. **모두 보기**를 선택하면 나머지도 표시됩니다. 동시에 진행할 수 있는 실행은 최대 5개입니다. 요청이 그보다 많으면 대표 봇이 혼자 답변하고 그 사실을 알려 줍니다.

### 고급 설정

여기 있는 설정은 모두 그대로 두셔도 됩니다.

**JEV**

| 설정 | 처음 값 | 의미 |
|---|---|---|
| JEV 반영 방식 | 돕기 | **지켜보기만**: JEV에 물어보지만, 그 답변은 결과에 영향을 주지 않습니다. **돕기**: 이미 조건에 맞는 봇들에 JEV가 점수를 더해 줍니다. **엄격하게**: 사용자가 설정한 규칙이 허용하는 봇 중에서 JEV의 답변이 분명하면 그 봇으로 결정합니다. JEV 모델을 보정하기 전까지는 "엄격하게"도 "돕기"와 똑같이 동작합니다. |
| 반영할 최소 JEV 확신도 | 45% | 이 값보다 낮은 답변은 무시합니다. |

**규칙**은 위에서 아래로 차례대로 확인하며, 가장 먼저 맞는 규칙으로 결정됩니다. 규칙에서는 요청에 들어간 단어, 필요한 능력, 파일 변경 여부, 언어(한국어인지 아닌지)를 확인할 수 있습니다. 사용자가 입력한 조건이 모두 맞아야 합니다. 그런 다음 일을 보낼 곳을 순서대로 최대 네 곳까지 고르세요. 봇, 그룹, 대표 봇, 팀 전체 중에서 고를 수 있습니다. 조건이 없는 규칙은 항상 맞으므로 맨 아래에 두세요. 규칙은 16개까지 만들 수 있습니다. 규칙은 언제나 JEV보다 우선합니다.

**그룹**은 같은 일을 하는 봇들을 한 이름으로 묶어 둡니다. 그러면 규칙으로 그 봇들 모두에게 일을 보낼 수 있습니다. 각 그룹마다 누가 일을 맡을지 정합니다. 가장 잘 맞는 봇, 대표 봇이 추천한 봇, 가장 한가한 봇, 또는 모두 돌아가며 맡는 방식 중에서 고를 수 있습니다. 그룹은 8개까지 만들 수 있습니다.

**제한과 계획**

| 설정 | 처음 값 | 허용 값 |
|---|---|---|
| 맡을 봇 고르는 방법 | 가장 잘 맞는 봇, 비슷하면 한가한 봇 | 그룹과 같은 네 가지 선택지 |
| 요청을 나누는 방법 | 대표 봇이 계획을 씀 | 또는: 모델 없이 목록만 나눔. 이때는 어떤 부분도 파일을 바꿀 수 없습니다 |
| 요청 하나를 나누는 최대 수 | 5 | 1~8 |
| 동시에 진행하는 수 | 3 | 1~3 |
| 부분별 추가 시도 | 1 | 0~2 |
| 부분별 제한 시간 (초) | 180 | 30~600 |
| 연속으로 몇 번 실패하면 쉴지 | 2 | 0~10; 0이면 쉬지 않습니다 |
| 쉬는 시간 (초) | 120 | 10~1800 |
| 대표 봇이 결과를 모아 최종 답변 쓰기 | 켜짐 | 꺼짐: 각 부분의 결과를 그대로 받습니다 |
| 맡을 봇이 없으면 대표 봇이 대신하기 | 켜짐 | 꺼짐: 해당 부분은 처리하지 않습니다 |
| 팀에서 한 일을 봇이 기억하기 | 꺼짐 | 꺼짐으로 두면 웹페이지나 다른 봇에서 온 글이 봇의 장기 기억에 저장되지 않습니다. |

**지시 사항**은 대표 봇에게 주는 두 가지 글입니다. 하나는 계획용이고, 다른 하나는 최종 답변용입니다. 예를 들어 "열 줄 이내"처럼 쓸 수 있습니다.

**봇을 얼마나 잘 골랐는지**에서는 JEV와 단어 규칙이 얼마나 자주 같은 봇을 골랐는지, 그리고 사용자가 바로잡은 부분에서 어느 쪽이 맞았는지 보여 줍니다. 서로 같은 선택을 했다고 해서 맞은 것은 아닙니다. 어느 쪽이 맞았는지는 사용자가 바로잡은 내용으로만 알 수 있습니다.

## 봇 그림과 봇 편집기

모든 봇에는 8가지 그림(제오, 누비, 달칵, 꼼, 톡, 재깍, 메모, 픽셀) 중 하나를 지정할 수 있습니다. 그림이 없으면 화면에 봇의 머리글자가 표시됩니다.

**세션 · 오케스트레이터** 화면의 봇 카드에서 **편집**을 선택하거나, 팀 화면에서 **봇 편집**을 선택하세요.

| 항목 | 설명 |
|---|---|
| 이름, 하는 일 | 카드에 표시됩니다. 팀이 알맞은 봇을 찾을 때도 이 설명을 참고합니다. |
| 그림 | 8가지 그림 중 하나 또는 머리글자 |
| 성격과 규칙 (SOUL.md) | 여기에 적은 글은 이 봇에게 보내는 모든 요청에 포함됩니다. 비밀번호나 키처럼 보이는 내용이 있으면 파일에서만 바꿀 수 있습니다. |
| 모델 | "자동" 또는 특정 모델입니다. 다음 작업부터 적용됩니다. |
| 접근 권한 | 읽기 전용으로 두거나 프로젝트 폴더 안의 파일 변경을 허용합니다. 허용해도 JeoBts는 파일을 바꿀 수 있는 작업을 시작하기 전에 사용자에게 물어봅니다. 파일마다가 아니라 작업마다 한 번 묻습니다. |
| 코드용 프로젝트 폴더 | 봇이 파일을 바꾸는 폴더입니다. 예: `~/projects/my-app`. 비워 두면 작업 폴더를 씁니다. |
| 작업 폴더 | 봇이 대화할 때 이 폴더에서 시작합니다. 에이전트에 따라 이 폴더의 파일을 읽을 수 있습니다. |
| 읽기 전용일 때도 연결된 도구(MCP) 쓰기 | 읽기 전용 봇도 연결된 도구를 쓸 수 있게 합니다. |
| 도구, 스킬 | 기본값, 고른 것만, 또는 사용 안 함 |
| 추가 스킬 폴더 | 여기서는 사용을 해제하는 것만 할 수 있습니다. |

두 폴더는 JeoBts를 실행하는 컴퓨터에서만 보고 바꿀 수 있고, 연결한 기기에서는 할 수 없습니다. 이미 있는 폴더여야 합니다. 저장해 둔 폴더의 이름이 바뀌었거나 드라이브가 연결되지 않았으면 편집기가 그 항목에서 알려 줍니다. 홈 폴더 자체, 숨김 폴더, `~/Library`, 시스템 폴더, JeoBts의 폴더는 거부되며, 그런 폴더로 이어지는 링크도 마찬가지입니다. `jbs edit <slug> --coding-workspace <폴더>`와 같은 검사입니다. 전체 접근 권한이 있는 봇의 폴더는 터미널에서만 바꿀 수 있습니다.

전체 접근 권한은 터미널에서만 줄 수 있습니다(`jbs edit <slug> --access full`). 신중하게 사용하세요. 전체 접근 권한이 있는 코딩 봇에게 터미널에서 일을 맡기면, 지정된 코딩 폴더의 파일을 묻지 않고 바꿉니다. 브라우저, 팀, 채널, 예약 작업에서는 그래도 먼저 물어봅니다. 그림과 성격도 터미널에서 설정할 수 있습니다.

```bash
jbs edit helper --avatar memo --soul-file ./SOUL.md
jbs edit helper --clear avatar
```

바꾼 내용이 있는 상태로 편집기를 닫으면, 변경 사항을 버리기 전에 먼저 물어봅니다.

## 기기와 호스팅

이 부분은 **프로바이더 · JEV** 화면(`5`)의 맨 아래에 있습니다. 여기에서는 터널의 공개 주소를 저장하고, 연결 코드를 만들며, 기기를 확인하고 삭제할 수 있습니다. 백그라운드에서 예약 작업과 채널이 동작하도록 켤 수도 있습니다. 화면을 앱으로 설치하는 방법도 보여 줍니다.

이 설정은 JeoBts를 실행하는 컴퓨터에서만 바꿀 수 있습니다. [HOSTING.ko.md](./HOSTING.ko.md)에서는 각 단계를 설명하고, 연결한 기기가 할 수 있는 일을 목록으로 안내합니다.

## 스크린샷

실제 화면을 녹화했습니다. 처음 네 개와 휴대폰 녹화의 답변은 실제 모델이 아니라 `codex` 명령을 대신하는 대역 프로그램이 썼고, Slack으로 보낸 것은 없습니다. 휴대폰 녹화를 뺀 네 개는 영어 화면입니다.

![세션 화면: 새 세션을 만들고, 룸만 골라 보고, 아래에서 봇과 룸을 보는 모습](./assets/ui-orchestrator.gif)

*세션 · 오케스트레이터: 대화, 룸, 채널 세션이 카드로 나옵니다. 새로 만들거나, 골라 보거나, 카드에서 바로 글을 쓸 수 있습니다.*

![Discord · Slack 화면: Slack 채널을 연결하자 봇이 아직 답할 수 없는 이유와 할 일이 카드에 나오는 모습](./assets/ui-channels.gif)

*Discord · Slack: 환경 변수 이름으로 채널을 연결합니다. 어떤 변수가 설정되어 있는지, 봇이 왜 답할 수 없는지 카드에 나옵니다.*

![대화 화면: 질문에 답을 받고, 두 번째 작업을 승인하고, 여러 봇이 있는 룸을 여는 모습](./assets/ui-chat.gif)

*대화 · 룸: 질문하고, **승인 요청 포함** 작업을 `[1]`로 승인하고, 여러 봇이 있는 룸으로 옮겨 갑니다.*

![작업 화면: 검색으로 목록을 줄이고 작업의 자세한 내용을 여는 모습](./assets/ui-tasks.gif)

*작업 · 확인함: 승인을 기다리는 일이 맨 위에 나옵니다. 검색하고, 골라 보고, **상세**에서 자세한 내용을 봅니다.*

<p align="center">
  <img src="./assets/ui-mobile-ko.gif" alt="휴대폰에서 연 JeoBts: 제오와의 대화에서 요청이 세 봇에게 나뉘고 최종 답변이 나오는 모습" width="320" />
</p>

*휴대폰(`390×844`)에서 팀에 일을 맡기고, 계획부터 최종 답변까지 보는 모습입니다.*

아래 네 개는 예전 녹화입니다. 팀 화면이 생기기 전에 실제로 로그인된 에이전트(`agy-cli` / `claude-cli`), `advisory` 모드의 로컬 JEV 게이트웨이, 실제 `jbs evolve cua-eval` 영수증으로 녹화했습니다. 지금은 메뉴에 항목이 하나 더 있고, **프로바이더 · JEV** 화면은 **AI 연결하기**로 시작합니다. 파란 점은 클릭 위치입니다.

![JeoBts 스킬 승인](./assets/ui-skills.gif)

*스킬 승인: 목업 없는 실제 초기 상태이며 소유자 확인 기반 승격/복원을 지원합니다.*

![JeoBts 프로바이더 및 실시간 JEV 라우팅 화면 (한국어 밝은 Orca 모드)](./assets/ui-jev-ko-light.gif)

*프로바이더 · JEV (밝은 Orca, KO): 실제 로그인된 OAuth CLI, API/로컬 프로바이더 카드, 실시간 로컬 JEV `advisory` 모드 전환기 및 텔레메트리.*

![JeoBts 지식 · 온톨로지](./assets/ui-ontology.gif)

*지식 · 온톨로지: 목업 없는 실제 `kg.db` 용량 바, 불변성 검사, 드리프트 모니터링.*

![JeoBts 브라우저 · CUA](./assets/ui-cua.gif)

*브라우저 · CUA: 기본 비활성이며 실제 `jbs evolve cua-eval`의 `Receipt v2` 커버리지 `100%`(`2/2`), 두 시도 모두 `BLOCKED`입니다.*

## 보안 모델

| 계층 | 적용 내용 |
|---|---|
| 연결 예산 | 전용 `MAX_SSE_CONNS = 16` 예산(`MAX_CONNS = 32`, `MAX_PROXY_CONNS = 16`과 완전 분리). 연결 종료·오류·패닉 시 RAII drop guard로 즉시 반환. |
| Host, Origin 및 CSRF | 엄격한 `Host` 검증(DNS 리바인딩 방어), 정확한 루프백 `Origin`(`http://127.0.0.1:<port>`, `http://localhost:<port>`, `http://[::1]:<port>`) 또는 사용자가 설정한 공개 `https` origin 하나, `Sec-Fetch-Site` 검사 및 모든 변경 `POST /api/ui/*` 경로(`POST /api/ui/auth`, `POST /api/ui/pair` 제외)의 상수 시간 세션별 `X-Jeo-Csrf-Token` 헤더 검증을 강제합니다. 외부/유사/다른 포트 `Origin` 및 누락·불일치 CSRF는 HTTP `403`, 변경 경로의 `GET` 요청은 HTTP `405`를 반환합니다. 와일드카드 `*` CORS는 없습니다. |
| 공개 주소와 연결한 기기 | 공개 origin으로 들어온 요청은 Web UI, `/healthz`, 서명된 Slack·Discord 웹훅에만 닿으며, 나머지는 `403 public_origin_forbidden`을 반환합니다. 저장된 공개 주소가 없으면 터널이나 프록시를 거쳐 온 요청은 서명된 웹훅을 빼고 `403 public_address_not_saved`를 받습니다. 연결한 기기는 별도의 `jeo_ui_device` 쿠키(`HttpOnly; SameSite=Strict`, 공개 origin에서는 `Secure` 추가)를 받고, SQLite에는 그 비밀값의 SHA-256만 저장합니다. 연결한 기기와 공개 origin에서 로그인한 사용자는 [HOSTING.ko.md](./HOSTING.ko.md#연결한-기기에서-할-수-있는-일)에 적힌 변경만 할 수 있으며, 그 밖의 변경은 `403 owner_session_required`를 반환합니다. |
| 인증 및 세션 쿠키 | 시작 시 한 번 출력되고 저장되지 않는 CSPRNG 토큰(`getrandom`), 또는 `--token-env <VAR>`나 `--token-file <path>`로 지정한 토큰을 사용합니다(상수 시간 비교). 토큰 로그인은 24시간 동안, 또는 `JeoBts`를 멈출 때까지 유지됩니다. `Authorization: Bearer <token>`(유효하지 않은 `Authorization` 헤더는 쿠키 폴백 없이 fail-closed 거부) 및 `POST /api/ui/auth`가 설정하는 `jeo_ui_session` 쿠키(`HttpOnly; SameSite=Strict; Path=/`)를 지원하여 브라우저 `EventSource`가 URL 쿼리 토큰 없이 인증합니다. 쿼리 문자열 `token`/`auth`/`api_key`/`api-key`/`x-api-key`/`apikey`/`access_token`/`authorization`/`bearer`/`jeo_ui_session`/`session`/`key`는 HTTP `400`으로 거부됩니다. |
| 응답 헤더 | 정적, UI API, UI 오류, SSE 응답 전체에 적용: `Content-Security-Policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `Cache-Control: no-store`. (UI 라우팅 전 전송 계층 오류는 최소 JSON 오류로 즉시 종료됩니다.) |
| 에셋 및 페이로드 안전 | `include_str!` 내장 에셋(외부 CDN·폰트·Node 빌드 없음), `textContent` 전용 DOM 및 `createElementNS` SVG 아이콘(zero `innerHTML`/`outerHTML`/`insertAdjacentHTML`/인라인 JS/인라인 스타일), `redact_secrets` **이전**에 ANSI/C1/비가시·폭 없는 문자·BiDi(`is_invisible_or_bidi_char`)/OSC 52 제거(자가진화 REST/SSE 페이로드에는 `redact_secrets_and_pii` 추가 적용, 활성 토큰이 아닌 64자리 hex 해시 필드는 보존), REST·SSE 전반의 개행 분할 시크릿 및 활성 UI 토큰 마스킹, `bot.json`/`state.db` 저장 전 활성 UI 토큰 거부 적용. |

## REST API

세션을 시작하는 `POST /api/ui/auth`와 `POST /api/ui/pair`를 제외한 모든 `/api/ui/*` 경로는 Host/Origin/CSRF 검증 및 인증을 강제합니다.

| 엔드포인트 | 역할 |
|---|---|
| `POST /api/ui/auth` | 액세스 토큰을 `HttpOnly; SameSite=Strict; Path=/` `jeo_ui_session` 쿠키로 교환합니다. |
| `POST /api/ui/pair` | 연결 코드(`{code, label}`)를 `jeo_ui_device` 쿠키로 교환합니다. 틀렸거나 이미 썼거나 만료된 코드는 `401`, 1분에 10번을 넘게 시도하면 `429`를 반환합니다. |
| `POST /api/ui/logout` | 세션을 끝내고 쿠키를 지웁니다. 연결한 기기에서는 그 기기도 목록에서 제거됩니다. |
| `GET /api/ui/state` | 현재 대시보드 스냅샷(활성 봇, 기본값, 큐 요약, 런타임 플래그)을 조회합니다. |
| `GET /api/ui/tasks` | `?bot=<slug>&state=<state>&limit=<n>` 필터를 지원하는 작업 목록 조회. |
| `GET /api/ui/tasks/<id>` | 단일 작업 상세 및 관련 이벤트 이력 조회. |
| `POST /api/ui/tasks` | 새 작업을 적재하거나(`201`, `task`), 대표 봇이 메시지를 팀에 맡기면 팀 실행을 시작합니다(`202`, `run`)(`MAX_TASK_QUEUE_DEPTH = 64`, dry-run 하한, 라우터 `--model` 거부, 확인 위험 게이트 적용). |
| `POST /api/ui/tasks/<id>/confirm` | `NeedsConfirm` 작업의 선택지를 `BEGIN IMMEDIATE` 트랜잭션으로 원자적 확정합니다(REST `choice_index`는 0-based이며, Web UI 버튼·CLI `tasks confirm`·TUI `/confirm`은 모두 1부터 시작하는 `[1]`/`[2]`/`[3]` 라벨을 표시). |
| `POST /api/ui/tasks/<id>/cancel` | 비종료 작업을 취소합니다. |
| `GET /api/ui/bots/<slug>` | 성격 글을 포함해 봇 편집기에 표시하는 모든 내용을 조회합니다. 폴더는 이 컴퓨터의 소유자에게만 보입니다. |
| `POST /api/ui/bots/<slug>/config` | 이름, 설명, 그림, 성격, 접근 권한, 폴더(`workspace`, `coding_workspace`), 도구, 스킬, 모델/프로바이더 및 `ThinkingLevel`을 갱신합니다(라우터 `--model` 거부 및 `#[serde(alias = "xhigh")]` → `max` 매핑 적용). 거부된 폴더에는 `field`와 `reason`이 담긴 `400`을 반환합니다. |
| `POST /api/ui/bots/<slug>/reset-chat` | 해당 봇의 프로세스 로컬 UI 표시 기준선(`/new` 컷오프)을 갱신합니다(`state.db`에는 저장하지 않음). `X-Jeo-Csrf-Token` 필수. |
| `GET /api/ui/evolve/overview` | 자가진화 통합 스냅샷 조회(JEV 라우팅 추적, 벌크헤드/서킷 브레이커, RTK 절감, 유휴 P2 평가, 온톨로지 드리프트·Ring-16 스냅샷, `kg.db` vs `256 MiB`, `NeedsConfirm`/격리 스킬, CUA 게이트). `?bot=<slug>` 선택 지원. |
| `POST /api/ui/evolve/jev/mode` | CSRF 보호 실시간 JEV 모드 전환(`off\|shadow\|advisory\|enforce`). `jev.json`을 갱신하고 SSE `evolve_update`를 발행합니다. |
| `GET /api/ui/orch` | 오케스트레이터 통합 부트스트랩(`orch`, `backends`, `sessions`, `channels`, `rooms`, `ingress_paths`). |
| `POST /api/ui/bots` | 봇 생성(`readonly`/`worktree-write`; HTTP `full`은 `403`). `slug`가 없으면 이름으로 만들고, 이미 쓰고 있으면 번호를 붙입니다(`bot`, `bot-2`). 직접 보낸 `slug`를 이미 쓰고 있으면 `409`를 반환합니다. 슬러그 문제일 때는 응답에 `field`와 `reason`이 있습니다. |
| `POST /api/ui/bots/<slug>/pause` · `/remove` | 봇 일시정지/재개 또는 제거(채널·세션 참조 시 `409`). 대표 봇을 제거하면 팀이 꺼집니다. 팀 실행을 이끈 적이 있는 봇을 제거하면, 지금은 대표 봇이 아니어도 그 실행 기록이 함께 삭제됩니다. 화면은 한 번 더 묻기 전에 이를 알려 줍니다. |
| `GET\|POST /api/ui/sessions` | 영속 `bot_sessions`(`direct\|room\|discord\|slack`) 목록 조회 및 생성. |
| `POST /api/ui/sessions/<id>/update` · `/delete` · `/dispatch` | 세션 수정, 삭제, 프롬프트 디스패치(`direct` 작업, 비동기 `room` 전송, Discord/Slack `send`/`ask_and_send`/`poll_once`). 일시 중지하거나 보관한 세션은 `409`를 반환합니다. 연결한 기기나 공개 주소에서 보낸 Discord/Slack 동작은 `403`을 반환합니다. |
| `GET\|POST /api/ui/channels` | Discord/Slack 채널 조회(환경 변수 준비 상태·커서·감사·폴링 상태 포함) 및 추가(환경 변수 이름 전용). `problems`는 그 채널에서 답할 수 없는 봇과 그 이유의 목록이며, 문제가 없으면 비어 있습니다. |
| `POST /api/ui/channels/<name>/update` · `/remove` · `/test` · `/send` · `/reset-cursor` | 커서 보존 제자리 수정, 제거, 연결 테스트, 메시지 전송, 커서 초기화. |
| `POST /api/ui/channels/<name>/listen/start` · `/listen/stop` | 취소 가능한 백그라운드 `channel_listen_with_stop` 폴링 스레드 시작/중지. |
| `GET\|POST /api/ui/rooms` · `GET /api/ui/rooms/<id>` | 멀티봇 룸 조회·생성 및 상세(`room`, `messages`, `handoffs`). |
| `POST /api/ui/rooms/<id>/post` · `/stop` · `/remove` | 비동기 룸별 FIFO 전송(`202`), 중지(일하고 있는 에이전트도 함께 멈춤), 참조 보호 제거(채널 연결 시 `409`). |
| `GET /api/ui/team` | 팀 설정, 팀원과 상태, 기본 봇, JEV 상태, 통계, 최근 실행을 조회합니다. |
| `POST /api/ui/team/config` | 팀을 저장합니다. 그사이 다른 곳에서 저장했다면 `409`를 반환합니다. |
| `POST /api/ui/team/templates` | 기본 봇을 만들어 팀에 넣습니다. |
| `POST /api/ui/team/route-preview` | 요청을 누가 맡을지 보여 줍니다. 아무것도 실행하지 않습니다. |
| `POST /api/ui/team/run` | 팀 실행을 시작합니다(`202`). |
| `GET /api/ui/team/runs/<id>` · `POST .../approve` · `POST .../cancel` | 실행을 조회, 승인, 취소합니다. |
| `POST /api/ui/team/runs/<id>/items/<n>/resolve` · `/worker` | 부분 작업에 대한 질문에 답하거나, 맡았어야 할 봇을 기록합니다. |
| `GET /api/ui/hosting` | 공개 주소, 기기, 서비스 상태를 조회합니다. 연결한 기기에는 자기 자신만 보입니다. |
| `POST /api/ui/hosting/config` · `/pair-code` | 호스팅 설정을 저장하거나 연결 코드를 만듭니다. `JeoBts`가 실행 중인 컴퓨터에서만 할 수 있습니다. 거부된 설정에는 `reason`이 담긴 `400`을 반환합니다. |
| `POST /api/ui/hosting/devices/<id>/revoke` | 기기를 제거합니다. 연결한 기기는 자기 자신만 제거할 수 있습니다. |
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
| `GET /api/ui/accounts` · `POST /api/ui/accounts/select` | `JeoBts`가 관리하는 CLI 계정을 조회하거나 사용할 계정을 고릅니다. |
| `POST /api/ui/agents/refresh` | CSRF 보호 CLI 에이전트·공식 로그인 상태·탐색 모델 재점검. 대화형 TTY 로그인을 절대 실행하지 않습니다. |
| `POST /api/ui/agents/select` | CSRF 보호 Orca 계정 및/또는 기본 모델·역할(`chat\|coding\|both`) 선택을 엄격한 정책 검증과 함께 `router.json`에 반영. |
| `POST /api/ui/agents/sync-router` | CSRF 보호 비파괴 동기화로 로그인된 CLI 에이전트와 모델을 `router.json`(`default`, `coding` 프로필)에 추가. |
| `POST /api/ui/code` | CSRF 보호 코딩 에이전트 실행기(`bot`, `prompt`, 선택 `agent`, `model`, `workspace`, `thinking`, `dry_run`, `parent_task_id`). `validate_coding_workspace_path`, `ToolGate`, `Receipt v2`를 강제하고 클라이언트의 `confirm_owner`를 항상 무시하며, **모든** HTTP 출처 비드라이런 코딩 실행(`full` 봇 포함)에 HITL 승인(`NeedsConfirm` `[1]`/`[2]`/`[3]`)을 요구합니다(`full` 봇에 대한 HTTP `role=coding` 설정은 `403`으로 거부). 호스트 절대 워크스페이스 경로는 REST/SSE 응답 및 `bot_audit_events`에서 마스킹됩니다. |

`POST /api/ui/auth`와 `POST /api/ui/pair`를 제외한 모든 변경 `POST /api/ui/*` 경로에는 세션별 `X-Jeo-Csrf-Token` 헤더가 필요합니다. 브라우저는 이 값을 `POST /api/ui/auth`나 `POST /api/ui/pair`에서 받아 `localStorage`에 보관하므로 새로고침해도 다시 로그인할 필요가 없습니다. `HttpOnly` 쿠키가 없으면 이 값만으로는 아무것도 할 수 없습니다. `GET /api/ui/state`는 bearer 토큰을 보낸 클라이언트에만 이 값을 반환합니다.

## SSE 실시간 스트림

`GET /api/ui/events`(선택적 `?bot=<slug>` 검증 쿼리로 `snapshot.evolve`와 `evolve_update`를 선택된 봇으로 스코핑; 잘못된 슬러그는 `400`, 미존재 봇은 `404`)는 브라우저의 지수 백오프 자동 재연결과 함께 실시간 서버 전송 이벤트를 제공합니다.

- 이벤트 종류: `snapshot`(`evolve`, `orch`, `backends`, `sessions`, `channels`, `rooms`, `team`, `ingress_paths` 포함), `task_update`, `needs_confirm`, `bot_update`, `orch_update`(세션, 채널, 룸, 팀), `evolve_update`(`bot` 포함), `ping`.
- SPA에서 봇을 전환하면 기존 `EventSource`를 닫고 `/api/ui/events?bot=<slug>`로 재연결하며, `payload.bot !== state.selectedBot`인 `evolve_update`는 무시합니다.
- 짧은 SQLite WAL 읽기만 수행하며(`state.db`/`kg.db` 핸들을 프레임 전송·대기 전에 즉시 해제) 스트리밍 중 락을 유지하지 않습니다.
- `evolve_update`를 포함한 모든 프레임 전송 전에 세션 유효성을 재확인하여 로그아웃 시 열린 쿠키 SSE 스트림이 즉시 종료됩니다.
- 논블로킹 연결 해제 감지로 닫힌 탭의 `MAX_SSE_CONNS` 슬롯을 즉시 반환합니다.

## 전용 자가진화 · JEV 뷰 (한/영, 다크/라이트)

각 제어 평면 메뉴는 좌측 사이드바(`5`–`8`)의 전용 전체 폭 뷰를 사용하며, `textContent` 전용 한/영 DOM, 네이티브 `<progress>` 미터 및 클릭으로 펼치는 축약 `SHA-256`/영수증 해시 배지를 제공합니다.
1. **스킬 승인 (`6`)**: 명시적 `owner_confirmed` 체크박스(`decision:<bot>:<skill>:<content_sha256>` / `restore:<bot>:<batch>:<content_sha256>` 키로 해시 변경 시 체크 자동 해제), `content_sha256` 및 디스크 해시 불일치 경고, 린트 검출, 시각 평가 바(`d3_stage2_preserved_bps`, `rubric_score_bps`, `comparative_delta_bps`, `passed`, `jev_receipt_sha256`), 격리 유예 일수, `can_approve_promote`/`can_approve_retire` 제어, 승인/거절/보류 버튼, `.quarantine/` 복원 카드 및 등록 스킬 테이블.
2. **지식 · 온톨로지 (`7`)**: `drift_halted` 경고 배너, KPI 카드(타입/술어/엔티티/엣지/드리프트 점수), `kg.db` `256 MiB`(`max_page_count = 65536`) `<progress>` 용량 바, 불변성 위반 내역 및 **인라인 2단계 롤백 확인**이 적용된 Ring-16 스냅샷 타임라인.
3. **프로바이더 · JEV (`5`)**: **AI 연결하기**로 시작하며, **OAuth CLI 프로바이더**(`[OAuth]` 배지, `JeoBts` 관리 계정 전환기[`applies_to_direct_cli: true`], 별도 Orca 호스트 선택기[`applies_to_direct_cli: false`], `프로바이더 새로고침`/`라우터 동기화`)와 **API · 로컬 프로바이더**(`openai`, `anthropic`, `gemini`, `openrouter`, `ollama`, `llama-cpp`, `vllm` 카드: 추천/커스텀 모델 ID 입력, `llama-cpp`/`vllm`용 `로컬(키 없음)` / `저장된 API 키` / `환경 변수` 3옵션 인증 선택기, 저장된 API 키 `0600` 비밀번호 필드 또는 환경 변수 이름, SSRF 검증 기본 URL, `저장`/`저장값 테스트`/`선택한 봇에 사용`/`기본 라우트`/`제거`; API 키 원문 재노출 및 브라우저 저장소 저장 금지)를 지원합니다. 하단에 런타임 모드, RTK 절감, 벌크헤드·유휴 P2 평가, 서킷 브레이커, 최근 라우팅 결정 및 `Receipt v2` 감사 기록을 표시합니다.
4. **브라우저 · CUA (`8`)**: 기본 비활성 옵트인 안전 히어로(`jbs evolve cua-eval` 및 `/rpc` `cua.evaluate` 정책 게이트 연결; 외부 OS GUI 드라이버 미포함), 정직한 `Receipt v2` 커버리지(평가 0건 시 `0/0`), 허용/거부/`needs_confirm` KPI 카드, 가드레일 요약 및 최근 거부 기록.

### 동적 OAuth · API 모델 선택기 및 코딩 에이전트 입력기

- **모드 / 모델 선택기**: `GET /api/ui/providers`에서 동적으로 채워지며 라우터 프로필(`router:*`)과 함께 로그인된 CLI 모델을 **`OAuth 모델 [OAuth]`**(`agent:<kind>/<model>`) 그룹으로, 설정된 API/로컬 모델(기본 + 커스텀 + 추천)을 **`API · 로컬 모델 [API/로컬]`**(`pinned:<provider>/<model>`) 그룹으로 제공하고, 설정된 라우트 및 `Custom pinned…` 항목을 함께 제공합니다. 로그아웃된 에이전트는 잠금 상태로 표시되며 라이브 선택에서 제외됩니다. `opencode`는 검증된 읽기 전용/무셸 대화 플래그가 없어 **코딩 역할 전용**(`supports_chat: false`)입니다.
- **대화 ↔ 코딩 에이전트 역할 전환**: 입력기에서 **대화**(`POST /api/ui/tasks`)와 **코딩 에이전트**(`POST /api/ui/code`)를 전환하고 워크스페이스 경로와 `드라이런` 토글을 지정합니다. 드라이런은 명령 미리보기와 `Receipt v2` 해시를 인라인으로 표시하며, 쓰기 가능 실행은 정확한 `agent`, `model`, 마스킹된 워크스페이스가 표시된 `[1]`/`[2]`/`[3]` HITL 승인 카드를 SSE로 표시합니다.
- **CLI 프롬프트 전달 방식 (stdin vs argv)**: `claude`, `codex`, `pi`, `jeo chat`은 **stdin**으로 프롬프트를 전달하며, 비대화형 stdin을 지원하지 않는 CLI는 **argv**(`agy`는 `-p=<prompt>`, `jeo launch`, `gemini -p`, `opencode run -- <prompt>`)로 전달하므로 로컬 `ps` 노출 가능성을 고려해 argv 기반 CLI 프롬프트에는 비밀값을 넣지 마세요.

## `jbs tui` 및 `state.db` v11 실시간 동기화

`jbs ui`와 `jbs tui`는 SQLite WAL `state.db`(`SCHEMA_VERSION = 11`; 세션, 작업, 팀 실행, 연결한 기기 포함; `kg.db` v1과 분리)를 공유하여 상태를 실시간 동기화합니다.

- **드라이런 격리 (`only_dry_run`)**: `--dry-run` 실행기는 `--dry-run`으로 저장된 작업만 수거하며 일반 대기 작업은 `queued` 상태로 남겨둡니다.
- **원자적 수거 및 임대**: 작업 claim과 lease는 SQLite `BEGIN IMMEDIATE` 트랜잭션 안에서 원자적으로 처리됩니다.
- **순서 있는 종료 및 주기적 고아 작업 복구**: macOS와 Linux에서 `Ctrl+C` 또는 `SIGTERM`을 받으면 `jbs ui`는 새 요청을 받지 않고, 처리 중인 요청을 최대 10초, 자신이 실행 중인 작업을 최대 10초 기다린 뒤 남은 작업을 취소합니다. 다른 실행기가 맡은 작업은 건드리지 않습니다. `Ctrl+C`를 한 번 더 누르면 즉시 종료되며, Windows에서는 항상 즉시 종료됩니다. 갑자기 종료되어 `running`으로 남은 작업은 다음에 실행되는 `TaskExecutor`가 dead-PID와 lease 만료를 주기적으로 확인해 정리합니다.
- **양방향 TUI 동기화**: 실행 중인 `jbs tui`는 약 500 ms 주기로 `latest_task_event_id`를 짧은 SQLite WAL 읽기로 확인해 워터마크가 증가하면 태스크 목록과 `NeedsConfirm` 인박스를 자동 갱신하므로, Web UI에서 생성한 작업과 승인 요청이 수동 `/tasks` 없이 즉시 표시됩니다.
- 참고: UI에서 선택한 봇별 라우터 프로필 오버라이드와 `/new` `reset_after_task_id` 표시 기준선은 `state.db`에 저장되지 않는 프로세스 로컬 UI 상태입니다.

> 참고: `rattle/crates/task_fsm`과 미러링된 작업 상태·큐 상한은 정적 패리티 검사와 Rust 테스트로 검증되며, macOS `arm64` 환경에서는 `rattleCompilerExecuted: false`입니다.
