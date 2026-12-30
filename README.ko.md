<p align="center">
  <img src="./docs/assets/jeobts-hero.webp" alt="파스텔 색의 둥글고 귀여운 봇 여덟과 JeoBts 글자. 동그란 안경을 쓴 작은 빨간 가재 제오가 손을 흔듭니다" width="100%" />
</p>

<h1 align="center">JeoBts</h1>

<p align="center">
  <strong>내 컴퓨터에서 일하는 AI 봇 팀. 브라우저, 휴대폰, 터미널에서 사용합니다.</strong>
</p>

<p align="center">
  <a href="./README.md">English</a> · <a href="./README.ko.md">한국어</a>
</p>

<p align="center">
  <a href="#봇-팀">봇 팀</a> · <a href="#설치">설치</a> · <a href="#빠른-실행-가이드">빠른 실행 가이드</a> · <a href="#휴대폰이나-다른-컴퓨터에서-사용하기">휴대폰</a> · <a href="#실동작-웹-대시보드-및-자가진화-워크플로우">웹 대시보드</a> · <a href="#명령어-요약">명령어 요약</a> · <a href="#아키텍처-및-기능">아키텍처 및 기능</a> · <a href="#검증-벤치마크">벤치마크</a> · <a href="#문서">문서</a>
</p>

<p align="center">
  <img src="./docs/assets/jeobts-phone.webp" alt="휴대폰 화면 밖으로 몸을 내밀고 손을 흔드는 가재 제오. 하트가 달린 점선이 휴대폰과 노트북을 잇습니다" width="560" />
</p>

`JeoBts`(**Jeo Bots**의 줄임말, 명령어 `jbs`)는 내 컴퓨터에서 AI 봇을 실행합니다. 봇마다 성격, 메모리, 접근 권한이 따로 있습니다. 봇 하나가 다른 봇들을 팀으로 이끌 수도 있습니다.

- **봇과 대화**: 브라우저(`jbs ui`), 터미널(`jbs`), 또는 Discord와 Slack에서 봇과 대화합니다.
- **이미 쓰는 AI 활용**: `claude`, `codex`, `agy`처럼 로그인해 둔 명령줄 에이전트, API 키, Ollama 같은 로컬 모델을 쓸 수 있습니다. 첫 번째 AI가 응답하지 않으면 라우터가 다른 AI로 넘길 수 있습니다.
- **데이터는 내 컴퓨터에 보관**: 봇, 설정, 메모리, 대화 기록은 `~/.jeo-bot`에 남습니다. 선택한 모델에는 보낸 메시지와 관련 메모리처럼 답변에 필요한 내용만 전달됩니다.
- **결정은 사용자가**: 새 봇은 읽기 전용이고, 코딩 작업은 시작하기 전에 승인을 받습니다. 사용자가 터미널에서 전체 접근 권한을 준 봇만 터미널에서 이 승인을 건너뛸 수 있습니다.

`0.0.4`에서 새로 추가된 기능은 봇 팀, 휴대폰에서 사용하기, macOS·Windows·Linux용 설치 프로그램입니다. 전체 목록은 [`CHANGELOG.md`](./CHANGELOG.md)에 있습니다.

`JeoBts`는 `unsafe` 코드가 없는 Rust 2021로 작성했으며 [`jeo-code`](https://github.com/akillness/jeo-code)의 도메인 구조를 따릅니다.

> **이미지 안내**: 마스코트와 봇 팀 그림은 일러스트입니다. 아래쪽 GIF는 실행 중인 앱을 녹화한 화면입니다. 봇 팀이 나오는 녹화에서는 실제 모델 대신 대역 프로그램이 답하므로, 실제 답변은 다르게 나옵니다.

## 봇 팀

![한 줄로 선 봇 여덟. 왼쪽부터 픽셀, 누비, 달칵, 톡, 작은 단상 위의 제오, 꼼, 재깍, 메모입니다](./docs/assets/jeobts-team.webp)

대표 봇 하나에게만 말하면 됩니다. 대표 봇은 간단한 일에는 직접 답하고, 한 가지 일은 가장 잘 맞는 봇에게 넘기고, 큰 요청은 여러 부분으로 나눕니다. 봇들은 가능한 일을 동시에 처리하고, 사용자는 최종 답변 하나를 받습니다.

[JeoBts를 설치](#설치)하고 `jbs setup`을 한 번 실행해 모델을 연결한 뒤, 다음을 실행합니다.

```bash
jbs team templates install --all --korean   # 기본 봇 8개를 한국어 이름으로 추가, 제오가 대표 봇
jbs team enable                             # 팀 켜기
jbs team run "새 메모 앱으로 옮기는 일을 도와주세요:
1. 작은 팀에 맞는 메모 앱 세 가지 비교하기
2. 다음 주 전환 계획 세우기
3. 팀에 알리는 친근한 이메일 쓰기" --dry-run
```

`--dry-run`은 모델 없이 해 보는 테스트입니다. 누가 어떤 부분을 맡는지 보여 주며, 답변은 예시 문구입니다.

```text
  1. 작은 팀에 맞는 메모 앱 세 가지 비교하기 - 누비 (@nubi): done
  2. 다음 주 전환 계획 세우기 - 재깍 (@jaekkak): done
  3. 팀에 알리는 친근한 이메일 쓰기 - 톡 (@tok): done
```

실제로 일을 맡길 때는 `--dry-run`을 뺍니다. 제오가 계획을 세우고, 누비가 앱을 비교하고, 재깍이 전환 과정을 날짜와 단계로 정리하고, 톡이 이메일 초안을 씁니다. 그런 다음 제오가 세 결과를 답변 하나로 합칩니다. 실제 실행에서는 요청을 어떻게 나눌지 제오가 정하므로 테스트와 다르게 나뉠 수 있습니다.

**브라우저에서**: `jbs ui`를 실행하고, 출력된 주소를 열어 그 아래에 나온 토큰으로 로그인합니다. 첫 화면의 **시작하기**가 세 단계를 안내합니다. AI를 연결하고, **팀** 화면(단축키 `9`)에서 기본 봇을 추가한 뒤 **팀 사용**을 켜서 저장하고, 제오에게 말을 걸면 됩니다.

그다음부터는 브라우저에서, 또는 `jbs tui --bot jeo`나 `jbs chat --bot jeo`로 제오에게 바로 메시지를 보내면 됩니다.

![브라우저에서 제오와 나누는 대화: 세 가지 일이 담긴 요청이 누비, 톡, 꼼에게 나뉘고, 부분마다 상태가 표시된 뒤 최종 답변이 나오는 모습](./docs/assets/ui-team.gif)

*요청 하나, 봇 셋, 답변 하나입니다. 이 녹화의 답변은 실제 모델이 아니라 대역 프로그램이 썼습니다.*

| 봇 | 영어 이름 | 역할 | 맡길 일 |
|---|---|---|---|
| 제오 | Jeo | 비서실장, 팀의 대표 봇 | 여러 일이 섞인 요청 |
| 누비 | Nubi | 자료 조사 | 사실 확인, 비교, 출처 |
| 달칵 | Dalkak | 코딩 | 코드 읽기, 설명, 수정 |
| 꼼 | Kkom | 검토와 QA | 다 된 결과물의 점검 |
| 톡 | Tok | 메시지 작성 | 이메일, 답장, 공지 |
| 재깍 | Jaekkak | 일정과 계획 | 계획, 날짜, 다음 단계 |
| 메모 | Memo | 기록과 요약 | 요약과 회의록 |
| 픽셀 | Pixel | 디자인과 화면 문구 | 화면 구성과 화면 속 문구 |

- 모두 보통 봇입니다. 바꾸거나 일시정지하거나 삭제할 수 있고, 직접 만든 봇을 팀에 추가할 수도 있습니다. 팀을 이끈 적이 있는 봇을 삭제하면, 지금은 다른 봇이 팀을 이끌더라도 그 봇이 이끈 팀 실행과 답변이 함께 삭제됩니다. `jbs rm`과 웹 화면은 삭제하기 전에 이를 알려 줍니다.
- 처음에는 읽기 전용입니다. 파일 변경을 허용한 봇도 그런 일을 맡을 때마다 사용자의 승인을 기다립니다.
- 누가 어떤 일을 맡을지는 단어 규칙과 사용자가 정한 규칙으로 결정합니다. 선택 사항인 로컬 도우미 [JEV](./docs/SELF_EVOLVING.ko.md)를 실행 중이면 먼저 물어보고 봇을 고를 때 참고합니다. JEV가 없으면 규칙만으로 결정합니다.

규칙, 그룹, 승인과 모든 설정은 [`docs/TEAM.ko.md`](./docs/TEAM.ko.md)에서 설명합니다.

---

## 설치

아래 방법 중 하나를 고르세요. 어느 방법이든 `jbs`, `jb`, `jeobts` 명령이 설치됩니다.

### 설치 프로그램

| 시스템 | 내려받기 |
|---|---|
| macOS (Apple Silicon, Intel) | [jeobts-macos.pkg](https://github.com/akillness/jeo-bot/releases/latest/download/jeobts-macos.pkg) |
| Windows (x64, ARM64) | [jeobts-windows-setup.exe](https://github.com/akillness/jeo-bot/releases/latest/download/jeobts-windows-setup.exe) |
| Debian, Ubuntu | [x64 .deb](https://github.com/akillness/jeo-bot/releases/latest/download/jeobts-linux-x64.deb) 또는 [arm64 .deb](https://github.com/akillness/jeo-bot/releases/latest/download/jeobts-linux-arm64.deb) |
| 그 밖의 Linux (glibc 2.35 이상) | [x64 .tar.gz](https://github.com/akillness/jeo-bot/releases/latest/download/jeobts-linux-x64.tar.gz) 또는 [arm64 .tar.gz](https://github.com/akillness/jeo-bot/releases/latest/download/jeobts-linux-arm64.tar.gz) |

아직 서명되지 않은 설치 프로그램이라 처음 열 때 시스템이 확인을 요청합니다.

- **macOS**: 시스템 설정 > 개인정보 보호 및 보안 > "그래도 열기"
- **Windows**: "추가 정보" > "실행"

### 스크립트

macOS와 Linux:

```bash
curl -fsSL https://github.com/akillness/jeo-bot/releases/latest/download/install.sh | sh
```

Windows PowerShell:

```powershell
irm https://github.com/akillness/jeo-bot/releases/latest/download/install.ps1 | iex
```

스크립트는 내려받은 파일의 SHA-256을 확인하고 `~/.jeo-bot/bin`에 설치한 뒤, PATH에 추가할 명령을 보여 줍니다. Bun이나 Node.js는 필요 없습니다.

### Bun 또는 npm

```bash
bun add -g https://github.com/akillness/jeo-bot/releases/download/v0.0.4/jeobts-0.0.4.tgz
jbs
```

이 패키지에는 `postinstall` 스크립트가 없습니다. `jbs`를 처음 실행하면 시스템에 맞는 프로그램을 한 번만 내려받고 SHA-256을 확인합니다.

Node.js 20 이상이 있으면 같은 주소로 `npm install -g`를 써도 됩니다.

**Node.js가 없는 macOS와 Linux:** 아래 명령을 한 번 실행하기 전에는 `jbs`가 "node: No such file or directory" 오류로 멈춥니다. 업데이트할 때마다 다시 실행하세요. 두 옵션은 Bun이 현재 폴더의 `.env`와 `bunfig.toml`을 읽지 않게 합니다.

```bash
bun --env-file=/dev/null --config=/dev/null ~/.bun/bin/jbs --version
```

**Node.js가 없는 Windows:** Bun 대신 설치 프로그램이나 스크립트를 쓰세요. Windows에서는 `jbs`를 실행하는 폴더마다 Bun이 이 두 파일을 읽습니다.

### 소스에서 설치 (Cargo, Rust 1.87 이상)

```bash
git clone https://github.com/akillness/jeo-bot.git
cd jeo-bot
cargo install --path crates/jeo-bot-cli   # ~/.cargo/bin에 jbs 설치
```

### 업데이트와 삭제

| 설치 방법 | 업데이트 | 삭제 |
|---|---|---|
| macOS 설치 프로그램 | 새 `.pkg`를 그대로 설치 | `sudo rm /usr/local/bin/{jbs,jb,jeobts}` 실행 후 `sudo pkgutil --forget io.github.akillness.jeobts` |
| Windows 설치 프로그램 | 새 설치 프로그램 실행 | 설정 > 앱 > 설치된 앱 > JeoBts |
| `.deb` | 새 `.deb` 설치 | `sudo apt remove jeobts` |
| `.tar.gz` | 파일 교체 | 파일 삭제 |
| 스크립트 | 스크립트 다시 실행 | `~/.jeo-bot/bin`의 `jbs`, `jb`, `jeobts`와 PATH 설정 삭제 |
| Bun | `bun remove -g jeobts` 실행 후 새 버전 주소로 `bun add -g` | `bun remove -g jeobts` |
| npm | 새 버전 주소로 `npm install -g` | `npm uninstall -g jeobts` |

주소는 [릴리스 페이지](https://github.com/akillness/jeo-bot/releases)에 있습니다.

어떤 방법으로 삭제해도 봇, 설정, 메모리가 들어 있는 `~/.jeo-bot`은 남습니다. Bun이나 npm으로 설치했다면 버전마다 내려받은 프로그램도 `~/.jeo-bot/bin/<버전>/`에 남습니다. 이전 버전 폴더는 지워도 됩니다.

### 실행되는 프로그램

설치 프로그램과 스크립트는 프로그램 자체를 설치합니다. Bun이나 npm으로 설치한 `jbs`는 작은 실행기이며, 아래에서 먼저 해당하는 것을 실행합니다.

1. `JEO_BOT_BIN`을 설정했다면 그 파일만 사용합니다.
2. `~/.jeo-bot/bin/<버전>/`에 있는 같은 버전의 프로그램을 사용합니다. 없으면 GitHub 릴리스에서 내려받고, 크기와 SHA-256이 맞을 때만 설치합니다.

`JEO_BOT_NO_DOWNLOAD=1`을 설정했거나 소스 체크아웃에서 실행하면 아무것도 내려받지 않습니다. 이때 2번 프로그램이 없으면 직접 설치하거나 빌드한 프로그램을 `$JEO_BOT_HOME/bin/`, `dist/`, `~/.jeo-bot/bin/`, `target/release/`, `target/debug/`에서 찾습니다. 그래도 없으면 해결 방법을 보여 주고 멈춥니다.

`JEO_BOT_HOME`은 `~/.jeo-bot` 대신 쓸 폴더입니다. 다른 설정은 [docs/NPM_RELEASE.md](./docs/NPM_RELEASE.md)에 있습니다.

설치 확인:

```bash
jbs --version
jbs doctor
```

---

## 빠른 실행 가이드

### 1단계 — 가이드 설정 및 진단 (`jbs setup` / `jbs doctor`)

```bash
# 아직 로그인한 것이 없다면 먼저 에이전트에 로그인하거나 API 키를 추가합니다: jbs provider set openai
# (setup은 이미 있는 router.json을 덮어쓰지 않으므로 --no-sync를 붙여 여기서는 만들지 않습니다)
jbs auth login claude --no-sync

# 대화형 마법사입니다. 로그인된 CLI 에이전트, Orca 계정, 환경 변수의 API 키를 찾습니다.
# 로그인된 CLI 에이전트가 있으면 API 키가 필요 없습니다. 비밀 값은 출력하지 않습니다.
# Enter를 누르면 추천 값을 그대로 씁니다. 추천하는 봇 `secretary`는 아래 예시에서 사용합니다.
# 봇에는 프로젝트 폴더가 필요합니다. 그 폴더에서 실행하거나, 물어볼 때 경로를 입력합니다.
jbs setup

# 마법사 대신 질문 없이 같은 설정을 할 수도 있습니다. 라우터를 사용하는 `secretary` 봇을 만듭니다.
# 프로젝트 디렉터리에서 실행합니다(또는 --workspace <dir> 전달). $HOME에서는 실행하지 않습니다.
jbs setup --non-interactive --yes --default-bot secretary

# 파일을 만들지 않고 찾은 내용만 보여 줍니다.
jbs setup --non-interactive --dry-run --json

# 설치 상태를 점검합니다: 데이터베이스, 라우터, 로그인 상태, 오케스트레이션 백엔드, 정책 미러
jbs doctor
jbs doctor --json
```

> `--yes`, `--non-interactive`, `--dry-run` 중 하나를 붙이지 않으면 `jbs setup`에는 대화형 터미널이 필요합니다. 기존 `router.json`을 덮어쓰려면 `--force`가 필요합니다. **새 봇에는 프로젝트 폴더가 필요하며 `$HOME`은 쓸 수 없습니다.** `$HOME`에는 `~/.jeo-bot`이 있기 때문입니다. 프로젝트 디렉터리에서 실행하거나 `--workspace <dir>`을 붙입니다. 쓸 수 없는 폴더라면 이유를 알려 줍니다. 마법사는 다시 묻고, `--yes`를 붙였을 때는 아무것도 저장하지 않고 끝납니다.

> 연결된 AI가 없으면 봇은 답하지 않고 "no AI is connected" 오류가 나옵니다. `jbs login`으로 로그인하거나 API 키를 넣거나 로컬 모델을 연결하세요. `jbs provider list`를 실행하면 준비된 것을 볼 수 있습니다. 연결된 AI가 있는데 라우터가 쓰지 않는 경우에는 이를 바꾸는 명령어가 오류에 나옵니다. `[dry-run:`으로 시작하는 예시 문구는 `--dry-run`을 붙였을 때와 프로바이더를 `mock`으로 정한 봇에서만 나옵니다.

![JeoBts CLI 녹화 화면: version, doctor, ask, tasks, evolve status, policy verify](./docs/assets/cli-workflow.gif)

*CLI: `doctor`, `ask`, 승인이 필요한 작업, `evolve status`, `policy verify` (`Rattle compiler executed: false` 출력).*

![JeoBts 터미널 UI 녹화 화면: 대화, 6개 화면, 한국어 전환](./docs/assets/tui-workflow.gif)

*전체 TUI (`jbs`): 대화, `Alt+1..6`으로 전환하는 6개 화면, `/lang ko`.*

### 2단계 — 일상 대화, 전체 TUI 및 멀티 태스크 큐 (`jbs`, `tui`, `chat`, `ask`)

```bash
# 오프라인 테스트 (API 키나 로그인 불필요)
jbs ask secretary "오늘의 우선순위를 요약해 주세요" --dry-run

# 프로필을 지정한 라우터 (`default|fast|coding|reasoning|cheap|local`)
jbs ask secretary "이 Rust 오류 핸들러를 리팩터링해 주세요" --provider router --profile coding

# 로컬 Claude Code CLI 로그인 (토큰 복사 없음, 격리된 자식 환경)
claude auth status
jbs ask secretary "한 줄로 자기소개하고 2+3=?도 계산해 주세요" --provider claude-cli

# API 키 직접 사용 또는 로컬 Ollama 프로바이더
jbs ask secretary "안녕하세요" --provider openai --model gpt-4o-mini
jbs ask secretary "안녕하세요" --provider anthropic
jbs ask secretary "안녕하세요" --provider gemini --model gemini-2.5-flash
OLLAMA_HOST=http://127.0.0.1:11434 jbs ask secretary "안녕하세요" --provider ollama

# 전체 터미널 UI (TTY가 없거나 --plain을 붙이면 텍스트 대화로 전환됩니다)
# `jbs`만 실행하면 팀의 대표 봇이 열립니다. 대표 봇이 없으면 `secretary` 봇, 그것도 없으면 첫 번째 봇이 열립니다. 다른 봇은 --bot으로 엽니다.
# 단축키: Ctrl+M (모드/모델), Ctrl+T (사고 수준), Tab (포커스/자동 완성), x (취소)
# 슬래시 명령에는 /login, /api, /logout, /provider config|set|unset|test 등이 있습니다.
jbs
jbs tui --bot secretary

# 텍스트 대화 (봇마다 대화를 이어 갑니다. 새로 시작하려면 `/new`를 입력합니다)
jbs chat --bot secretary --provider router

# 작업 대기열. 터미널과 브라우저가 함께 쓰며 한 번에 4개까지 실행합니다.
jbs tasks submit secretary "릴리스 노트를 요약해 주세요" --thinking high --require-confirm
jbs tasks list
# 1부터 시작: [1] = 요청대로 진행 (웹 UI 버튼 및 TUI /confirm과 동일). 승인한 작업은 `jbs`나 `jbs ui`가 열려 있는 동안 실행됩니다.
jbs tasks confirm <task-id> 1
jbs tasks cancel <task-id>
```

> 사고 수준은 **`session > bot > global`** (`--thinking` / `/thinking` / `Ctrl+T` > `bot.json` > `router.json`) 순으로 적용됩니다. `bot.json`에 설정된 수준은 자동 선택이나 JEV가 정한 수준의 상한으로도 작용합니다. 상세 안내: **[`docs/TUI.ko.md`](./docs/TUI.ko.md)**(영문: **[`docs/TUI.md`](./docs/TUI.md)**).

### 프로바이더와 API 키 (`jbs login`, `jbs logout`, `jbs provider`)

| 종류 | 이름 | 필요한 것 |
|---|---|---|
| 로그인한 CLI 에이전트 | `agy-cli`, `claude-cli`, `codex-cli`, `jeo-cli`, `gemini-cli`, `pi-cli`, `opencode-cli` (코딩 전용) | `jbs auth login <agent>` |
| API | `openai`, `anthropic`, `gemini`, `openrouter` | API 키 |
| 로컬 또는 OpenAI 호환 서버 | `ollama` (`OLLAMA_HOST`, 루프백 전용), `llama-cpp` (`LLAMA_CPP_BASE_URL`), `vllm` (`VLLM_BASE_URL`) | 실행 중인 서버. `llama-cpp`와 `vllm`은 공개 `https://` 주소도 지원 |
| `router` | 위 항목 중 하나를 고르고 실패하면 다음 항목 시도 | `jbs setup` 또는 `jbs router init` |
| `mock` | 오프라인 예시 문구 | 필요 없음 (`--dry-run`) |

`jbs setup`과 `jbs router init`은 `--providers`를 생략하면 준비된 프로바이더를 모두 사용합니다. 특정 프로바이더를 우선하지 않습니다.

저장한 키는 다른 설정과 분리해 `$JEO_BOT_HOME/credentials.json`(`0600`)에 보관합니다. 키는 명령 인자로 받지 않으며 다시 보여 주지 않습니다. 키를 찾는 순서는 다음과 같습니다. **(1) `route.api_key_env`에 지정한 환경 변수, (2) `credentials.json`의 키, (3) 기본 환경 변수** (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY`/`GOOGLE_API_KEY`, `OPENROUTER_API_KEY`, `LLAMA_CPP_API_KEY`, `VLLM_API_KEY`).

```bash
# 프로바이더 로그인과 로그아웃 ("gemini"는 API 설정, "gemini-cli"는 CLI 로그인)
jbs login [provider]
jbs logout <agent|provider>

# 모든 프로바이더 목록 조회, 연결 테스트, 사용 가능한 모델 확인
jbs provider list [--skip-local-probe] [--json]
jbs provider models [provider] [--all] [--skip-local-probe] [--json]
jbs provider test <provider> [--timeout-ms <ms>] [--json]

# API 또는 로컬 프로바이더 설정 (키는 표준 입력, 숨김 프롬프트 또는 환경 변수로 전달; --local은 키 불필요)
printf '%s\n' "$OPENAI_KEY" | jbs provider set openai --model gpt-4.1 --api-key-stdin --sync-router
jbs provider set anthropic --model claude-sonnet-4-6 --api-key-env ANTHROPIC_API_KEY --sync-router
jbs provider set ollama --model llama3.2 --base-url http://127.0.0.1:11434 --sync-router
jbs provider set llama-cpp --local --model local-model --base-url http://127.0.0.1:8080/v1 --sync-router
jbs provider set vllm --local --model default --base-url http://127.0.0.1:8000/v1 --sync-router

# 준비된 프로바이더나 모델을 라우터 1순위 또는 특정 봇용으로 선택
jbs provider select openai --model gpt-4.1
jbs provider select agy-cli --bot secretary
jbs provider unset openai --sync-router
```

### 에이전트 로그인, 계정 및 코딩 (`jbs auth`, `jbs account`, `jbs code`)

`JeoBts`는 각 도구의 자체 명령으로 로그인 여부를 확인합니다. 다른 도구의 토큰, 키체인, 비공개 파일은 읽지 않습니다. 도구마다 여러 계정을 보관할 수도 있습니다. 계정마다 `$JEO_BOT_HOME/accounts/<agent>/<id>/`(`0700`) 폴더를 따로 씁니다. `jeo`는 업스트림 프로바이더 `anthropic|openai|gemini|antigravity|ollama`별 계정도 지원합니다. Orca 계정은 공식 `orca account` 명령을 통해 쓸 수 있습니다.

**`jbs account`로 만든 계정은 대화와 코딩 실행에 바로 적용됩니다 (`applies_to_direct_cli: true`). `orca account select`는 Orca가 실행하는 프로그램에만 적용됩니다 (`orca_selection_applies_to_direct_cli: false`).**

```bash
# CLI 에이전트별로 계정을 따로 보관
jbs account add --agent claude --label work --select
jbs account add --agent jeo --provider anthropic --label work-claude --select
jbs account list
jbs account select --agent claude --account work

# 특정 봇이나 단일 명령에 계정 지정
jbs create coder --agent claude --role coding --account work --coding-workspace "$PWD"
jbs ask secretary "우선순위를 요약해 주세요" --agent claude --account work
jbs code "파서 단위 테스트를 추가해 주세요" --agent jeo --account work-claude --workspace "$PWD" --dry-run

# 계정과 그 폴더 삭제
jbs account rm --agent claude --account work --confirm-owner

# 로그인 상태, Orca 계정, 모델 확인 (별칭: `jbs agents`)
jbs auth status
jbs auth models --all
jbs auth login claude
jbs auth select --agent agy --model gemini-4-neon-high --role both
jbs auth sync-router
jbs auth logout codex

# 코딩 에이전트에게 폴더 하나를 맡기기: 먼저 미리 보고, --confirm-owner로 승인
jbs code "파서 단위 테스트를 추가해 주세요" --workspace "$PWD" --dry-run
jbs code "파서 단위 테스트를 추가해 주세요" --agent agy --workspace "$PWD" --confirm-owner
```

### 3단계 — OpenAI / Anthropic 호환 프록시 (`jbs serve`)

다른 프로그램에서 라우터를 OpenAI나 Anthropic API처럼 쓸 수 있습니다. 먼저 로컬 서버를 시작합니다(`POST /v1/chat/completions`, `POST /v1/messages`, `GET /v1/models`, `GET /v1/router/status`, `/healthz`).

```bash
jbs serve --host 127.0.0.1 --port 7878
```

다른 터미널에서:

```bash
export JEO_BOT_TOKEN="$(jbs proxy-key show)"

# OpenAI 호환 채팅 완성
curl -fsS http://127.0.0.1:7878/v1/chat/completions \
  -H "Authorization: Bearer $JEO_BOT_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:coding","messages":[{"role":"user","content":"Rust의 Result를 설명해 주세요"}]}'

# Anthropic 호환 메시지
curl -fsS http://127.0.0.1:7878/v1/messages \
  -H "x-api-key: $JEO_BOT_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:reasoning","max_tokens":512,"messages":[{"role":"user","content":"WAL과 롤백 저널을 비교해 주세요"}]}'

# SDK 기본 URL
export OPENAI_BASE_URL=http://127.0.0.1:7878/v1
export OPENAI_API_KEY="$JEO_BOT_TOKEN"
export ANTHROPIC_BASE_URL=http://127.0.0.1:7878
export ANTHROPIC_API_KEY="$JEO_BOT_TOKEN"
```

> **다른 프로그램에는 로그인 토큰 대신 프록시 키를 주세요.** 이 키로는 `jbs serve`의 `/v1/models`, `/v1/chat/completions`, `/v1/messages`에만 접근할 수 있습니다. `jbs proxy-key rotate`를 실행하면 키가 교체되고 이전 키는 더 이상 작동하지 않습니다. 믿을 수 있는 프로그램에만 주세요. 키를 가진 프로그램은 설정해 둔 모든 에이전트와 봇을 쓸 수 있고, `codex` 같은 에이전트는 답변하는 동안 이 컴퓨터의 파일을 읽을 수 있습니다.

> 프록시는 텍스트만 처리합니다. `tools`, `functions` 또는 다른 콘텐츠가 포함된 요청은 HTTP `400` (`unsupported_feature`)으로 거부됩니다. 프로필, 서킷 브레이커 설정, SSE 스트리밍, 장애 조치에 대한 자세한 내용은 **[`docs/ROUTER.ko.md`](./docs/ROUTER.ko.md)** (영문: **[`docs/ROUTER.md`](./docs/ROUTER.md)**)에서 확인할 수 있습니다.

### 4단계 — 멀티 봇 룸과 3계층 메모리

```bash
# 읽기 전용 봇과 멀티 봇 룸 생성
jbs create Reviewer --slug reviewer --workspace "$PWD" --access readonly --provider router
ROOM_ID=$(jbs room create ops --members secretary,reviewer --max-hops 4 --max-turns 12 --json \
  | node -p "JSON.parse(require('fs').readFileSync(0,'utf8')).id")

# @mention 핸드오프와 NO_REPLY 무음 처리 드라이런
jbs room post "$ROOM_ID" "체크리스트 초안 작성 @secretary" \
  --dry-run --mock-reply "secretary=검토 @reviewer" --mock-reply "reviewer=NO_REPLY"

# 룸 중지
jbs room stop "$ROOM_ID"

# 3계층 메모리 (Core MEMORY.md / Recall FTS5 / Archival + 14일 SHA-256 삭제 가드)
jbs memory add secretary "간결한 아침 브리핑 선호" --tags schedule
jbs memory search 브리핑 --bot secretary
jbs memory stats secretary
jbs memory compact secretary --keep 20
jbs memory forget <memory-id>
```

### 5단계 — Discord & Slack 채널

JeoBts는 **환경 변수 이름만** 저장합니다. 원본 토큰이나 웹훅 URL은 절대 저장하지 않습니다. 서명된 웹훅(HMAC-SHA256 / Ed25519)과 폴링을 포함한 전체 설정 방법은 **[`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md)** (영문: **[`docs/CHANNELS.md`](./docs/CHANNELS.md)**)에 나와 있습니다.

```bash
jbs channel add ops-slack --kind slack --bot secretary \
  --webhook-env SLACK_WEBHOOK_URL --token-env SLACK_BOT_TOKEN \
  --signing-secret-env SLACK_SIGNING_SECRET --channel-id C01234567
jbs channel listen ops-slack --once --interval-secs 5 --dry-run
```

> 채널에 글을 쓰는 사람은 도구를 가진 에이전트와 대화할 수 없습니다. 채널에서 봇은 `claude`, `pi`, `jeo` 또는 API 프로바이더로 답하며, 모두 도구 없이 실행됩니다. 봇이 다른 에이전트로 고정되어 있으면 JeoBts가 메시지를 거부하고 무엇을 바꿔야 하는지 알려 줍니다. 코딩 봇은 작업을 대기열에 넣기만 하고, 사용자가 승인하기 전에는 아무것도 시작하지 않습니다.

### 6단계 — 범위 제한 MCP 도구와 최종 점검

```bash
# 봇에 허용한 MCP 도구 조회, 점검, 호출 (정책 게이트, 선택적 JEV 검사)
jbs mcp list secretary
jbs mcp check secretary
jbs mcp call secretary <server> <tool> --args-json '{}'
# 민감한 도구에 사용자 승인이 필요할 때 --confirm-owner 추가

# 상태, 라우터 서킷 브레이커, 순수 Rust 정책 미러 점검
jbs doctor --json
jbs router status
jbs policy verify
```

---

## 휴대폰이나 다른 컴퓨터에서 사용하기

JeoBts는 내 컴퓨터에서 계속 실행됩니다. 휴대폰, 태블릿, 노트북에서는 [Tailscale](https://tailscale.com/) 같은 비공개 터널로 같은 화면을 엽니다.

1. JeoBts를 계속 켜 둡니다. 아래 명령은 JeoBts를 지금 시작하고, 컴퓨터에 로그인할 때마다 다시 시작합니다(macOS는 launchd, Linux는 systemd 사용자 유닛, Windows는 예약 작업). 실행하면 주소와 로그인 토큰이 든 파일의 위치를 보여 줍니다.

   ```bash
   jbs service install
   ```

2. 같은 컴퓨터에서 터널을 시작합니다. Tailscale을 쓴다면:

   ```bash
   tailscale serve --bg 4789
   ```

3. 그 컴퓨터에서 `http://127.0.0.1:4789/`를 열고 로그인합니다. **프로바이더 · JEV** > **기기와 호스팅**에서 터널의 `https` 주소를 저장하고 연결 코드를 만듭니다.
4. 기기를 연결합니다.
   - **Android나 다른 컴퓨터:** QR 코드를 스캔하거나, 주소를 열고 코드를 입력합니다. 그다음 페이지를 설치하면 앱처럼 쓸 수 있습니다.
   - **iPhone이나 iPad:** 먼저 Safari에서 주소를 열고 페이지를 홈 화면에 추가합니다. 새 앱은 Safari와 로그인을 공유하지 않으므로, 코드는 새 앱에서 입력합니다.

코드는 한 번만 사용할 수 있고 5분 동안 유효합니다.

연결한 기기에서는 모든 대화를 읽고, 작업을 시작하거나 멈추고, **파일 변경을 포함한** 작업을 승인할 수 있습니다. Discord와 Slack에 글을 올리거나 설정, 봇, 로그인을 바꿀 수는 없고, 이미 봇에게 준 폴더만 쓸 수 있습니다. 기기는 언제든 제거할 수 있습니다.

[`docs/HOSTING.ko.md`](./docs/HOSTING.ko.md)에 시스템별 순서와 문제가 생겼을 때의 해결 방법이 있습니다.

---

## 실동작 웹 대시보드 및 자가진화 워크플로우

### 로컬 내장 웹 대시보드 (`jbs ui`)

대시보드는 `jbs` 프로그램에 포함되어 있으며 다른 서버에서 아무것도 불러오지 않습니다. `jbs tui`, `jbs tasks`와 같은 데이터베이스를 사용하므로 어디서나 같은 작업이 보입니다.

```bash
# 이 컴퓨터에서만 열리고(127.0.0.1:4789), 시작할 때마다 새 로그인 토큰을 출력합니다
jbs ui

# 봇을 고정하고 직접 준비한 토큰을 사용합니다 (--dry-run과 --no-executor도 사용할 수 있습니다)
export JEO_BOT_UI_TOKEN="$(openssl rand -hex 24)"
jbs ui --bot secretary --token-env JEO_BOT_UI_TOKEN

# 프록시 서버에서 같은 화면을 제공합니다 (기본값 http://127.0.0.1:7878/). 백그라운드 작업은 실행하지 않습니다
jbs serve --ui
```

`jbs ui`는 `http://127.0.0.1:4789/`, `jbs serve --ui`는 `http://127.0.0.1:7878/`을 열고 토큰으로 로그인합니다. 그 뒤 브라우저는 토큰이 아니라 `HttpOnly; SameSite=Strict` 쿠키를 보관하며, 변경 요청에는 `X-Jeo-Csrf-Token`이 따로 필요합니다. `jbs service install`을 쓰면 대시보드가 백그라운드에서 계속 실행되고, 다른 기기는 [연결 코드](#휴대폰이나-다른-컴퓨터에서-사용하기)로 로그인합니다.

사이드바에는 봇 전환(`+ 봇`), 활성 세션, **9개 메뉴**가 있습니다. 입력창 바깥에서 `1`부터 `9`까지 눌러 메뉴를 열고, `Esc`로 열린 패널을 닫습니다. 답변을 기다리는 항목이 있으면 상단 바에 **승인 대기**가 표시됩니다. 휴대폰에서는 메뉴가 화면 아래쪽에 있습니다.

- **오케스트레이터**: **세션 · 오케스트레이터** (`1`), **Discord · Slack** (`2`), **대화 · 룸** (`3`), **작업 · 확인함** (`4`), **팀** (`9`)
- **자가진화 · JEV**: **프로바이더 · JEV** (`5`), **스킬 승인** (`6`), **지식 · 온톨로지** (`7`), **브라우저 · CUA** (`8`)

**기기와 호스팅**은 **프로바이더 · JEV** 안에 있습니다. 승인 버튼 번호는 `jbs tasks confirm <id> 1` 및 TUI의 `/confirm`과 마찬가지로 `[1]`부터 시작합니다. REST 필드인 `choice_index`만 0부터 시작합니다. 사이드바 아래쪽에서 **라이트/다크/자동**, **프레임/컴팩트**, **EN/KO**를 전환할 수 있습니다.

> **녹화 안내**: 실제 화면을 녹화했습니다. 답변은 실제 모델이 아니라 `codex` 명령을 대신하는 대역 프로그램이 썼고, Slack으로 보낸 것은 없습니다. 휴대폰 녹화 말고는 영어 화면입니다.

![세션 화면: 새 세션을 만들고, 룸만 골라 보고, 아래에서 봇과 룸을 보는 모습](./docs/assets/ui-orchestrator.gif)

*세션 · 오케스트레이터: 대화, 룸, 채널 세션이 카드로 나옵니다. 새로 만들거나, 골라 보거나, 카드에서 바로 글을 쓸 수 있습니다.*

![Discord · Slack 화면: Slack 채널을 연결하자 봇이 아직 답할 수 없는 이유와 할 일이 카드에 나오는 모습](./docs/assets/ui-channels.gif)

*Discord · Slack: 환경 변수 이름으로 채널을 연결합니다. 채널의 봇이 모르는 사람에게 답할 수 없으면 카드가 이유를 알려 주고 알맞은 설정으로 안내합니다.*

![대화 화면: 질문에 답을 받고, 두 번째 작업을 승인하고, 여러 봇이 있는 룸을 여는 모습](./docs/assets/ui-chat.gif)

*대화 · 룸: 질문하고, **승인 요청 포함** 작업을 `[1]`로 승인하고, 여러 봇이 있는 룸으로 옮겨 갑니다.*

![작업 화면: 검색으로 목록을 줄이고 작업의 자세한 내용을 여는 모습](./docs/assets/ui-tasks.gif)

*작업 · 확인함: 승인을 기다리는 일이 맨 위에 나옵니다. 검색하고, 골라 보고, **상세**에서 자세한 내용을 봅니다.*

<p align="center">
  <img src="./docs/assets/ui-mobile-ko.gif" alt="휴대폰에서 연 JeoBts: 제오와의 대화에서 요청이 세 봇에게 나뉘고 최종 답변이 나오는 모습" width="320" />
</p>

*휴대폰에서 팀에 같은 일을 맡긴 모습입니다. 여기에서도 대역 프로그램이 답합니다.*

### 자가진화 · JEV 제어 뷰 (`jbs evolve`)

CLI 또는 사이드바의 4개 화면(`5`–`8`)에서 스킬 HITL 승격/격리, `kg.db` 온톨로지 드리프트 및 Ring-16 스냅샷, JEV 라우팅 추적·RTK 압축 절감량, 옵트인 CUA 정책 게이트를 통합 관리합니다.

```bash
# 통합 현황 및 CUA 게이트 상태 조회
jbs evolve status --bot secretary
jbs evolve cua-status --bot secretary

# 스킬 HITL 승인/은퇴 (`--confirm-owner` 필수, 디스크 SHA-256 일치 검증)
jbs evolve skill list --bot secretary
jbs evolve skill approve secretary release-brief --confirm-owner
jbs evolve skill quarantine secretary legacy-notes --reason "superseded by release-brief"
jbs evolve skill restore secretary --batch <batch-id>

# 온톨로지 드리프트 조회 및 원자적 Ring-16 롤백
jbs evolve kg ontology secretary
jbs evolve kg rollback secretary --version 1

# 선택적 JEV System-1 상태 및 섀도우 비교 리포트
jbs evolve jev status
jbs evolve jev shadow-report
```

> **녹화 안내**: 아래 네 개는 예전 녹화입니다. 팀 화면이 생기기 전에 실제로 로그인된 에이전트와 로컬 JEV 게이트웨이로 녹화했습니다. 지금은 메뉴에 항목이 하나 더 있고, **프로바이더 · JEV** 화면은 **AI 연결하기**로 시작합니다. 파란 점은 클릭 위치입니다.

![JeoBts 스킬 승인: 실제 빈 상태 및 소유자 승인 제어 화면](./docs/assets/ui-skills.gif)

*스킬 승인: 목업 없는 실제 초기 상태이며 소유자 확인 기반 승격/복원을 지원합니다.*

![JeoBts 프로바이더 및 실시간 JEV 라우팅 화면 (한국어 밝은 Orca 모드)](./docs/assets/ui-jev-ko-light.gif)

*프로바이더 · JEV (밝은 Orca, KO): 실제 로그인된 OAuth CLI, API/로컬 카드, 실시간 로컬 JEV `advisory` 모드 전환기 및 텔레메트리.*

![JeoBts 지식 · 온톨로지: 실제 kg.db 용량 및 드리프트 현황](./docs/assets/ui-ontology.gif)

*지식 · 온톨로지: 목업 없는 실제 `kg.db` 용량 바, 불변성 검사, 드리프트 모니터링.*

![JeoBts 브라우저 · CUA: 기본 비활성 상태와 실제 Receipt v2 평가 기록](./docs/assets/ui-cua.gif)

*브라우저 · CUA: 기본 비활성이며 실제 `jbs evolve cua-eval`의 `Receipt v2` 커버리지 `100%`(`2/2`), 두 시도 모두 `BLOCKED`입니다.*

> **보안 및 정직성 고지**: 브라우저 / CUA 실행은 **기본 비활성**(`~/.jeo-bot/jev.json`의 `cua.enabled = false`)이며 **외부 OS GUI 드라이버나 OS GUI 주입 기능은 아직 포함되어 있지 않습니다** — fail-closed 정책/위험/`Receipt v2` 게이트 파이프라인(`jbs evolve cua-eval` 및 `/rpc` `cua.evaluate`)만 연결되어 있습니다. 실제 Rattle/AnTT 형식 증명 컴파일은 x86-64 Linux + Bazel 환경에서만 가능합니다(`macOS arm64`에서는 `rattleCompilerExecuted: false`).

상세 문서: **[`docs/WEB_UI.ko.md`](./docs/WEB_UI.ko.md)**(영문: **[`docs/WEB_UI.md`](./docs/WEB_UI.md)**), **[`docs/SELF_EVOLVING.ko.md`](./docs/SELF_EVOLVING.ko.md)**(영문: **[`docs/SELF_EVOLVING.md`](./docs/SELF_EVOLVING.md)**).

---

## 명령어 요약

모든 명령어는 `jbs`, `jeobts`, 또는 짧은 별칭 `jb`로 동일하게 실행할 수 있습니다. `jbs <command> --help`를 실행하면 그 명령의 옵션이 나옵니다. 붙여 넣은 목록처럼 `-`로 시작하는 요청도 그대로 쓸 수 있습니다. `--` 뒤에 오는 내용은 옵션으로 보지 않습니다.

| 명령어 | 역할 |
|---|---|
| `jbs setup` | 라우터, 사고 수준, 첫 봇을 설정하는 안내 마법사(또는 `--non-interactive --yes`) |
| `jbs doctor [--json]` | 홈 폴더, 데이터베이스, 라우터, 로그인 상태, 오케스트레이션 백엔드, 정책 미러 점검 |
| `jbs [--plain\|--no-tui]` / `jbs tui` | 전체 터미널 UI(TTY가 없으면 텍스트 대화로 전환): `Ctrl+M`/`/mode`, `/agents`, `/role`, `/code`, `Ctrl+T` 사고 수준, `/team`, `NeedsConfirm` 확인함 |
| `jbs ui [--bot <slug>] [--port 4789] [--token-file <path>] [--public-origin https://<host>]` | 세션, 대화, 작업, 팀, 채널, 설정을 제공하는 웹 대시보드 |
| `jbs team [status]` / `jbs team enable\|disable\|host\|add\|remove\|templates\|jev` | 봇 팀 확인 및 설정 |
| `jbs team route\|run\|runs\|show\|why\|approve\|resolve\|cancel\|correct\|report\|eval` | 팀 작업 미리 보기, 시작, 진행 확인, 평가 |
| `jbs service install\|uninstall\|start\|stop\|status\|logs [--dry-run] [--port 4789]` | 대시보드를 백그라운드에서 실행하고 로그인할 때마다 시작 |
| `jbs proxy-key [show\|rotate]` | `jbs serve` 프록시를 사용하는 다른 프로그램용 키 |
| `jbs login [provider]` / `jbs logout <agent\|provider>` | CLI 에이전트 로그인·로그아웃 또는 API·로컬 프로바이더 설정 |
| `jbs provider list\|set\|unset\|select\|models\|test` | 프로바이더 및 저장된 API 키 관리 |
| `jbs auth\|agents status\|login\|logout\|models\|select\|sync-router` | CLI 에이전트(`agy`, `claude`, `codex`, `jeo`, `gemini`, `opencode`, `pi`) 로그인 및 Orca 계정 연동 |
| `jbs account add\|list\|select\|rm` | 격리 `0700` 멀티 프로바이더·멀티 계정 CLI 프로필 관리(`jeo --provider` 포함) |
| `jbs code "<prompt>" [--agent <id>] [--model <id>] [--workspace <dir>] [--dry-run] [--confirm-owner]` | 보호 경로 검사, `ToolGate`, `Receipt v2` 적용 워크스페이스 코딩 에이전트 실행 |
| `jbs tasks list\|show\|submit\|cancel\|confirm` | 작업 대기열 및 `NeedsConfirm` 확인함(한 번에 최대 4개 작업) |
| `jbs ask <bot> <prompt>` | 단발 질의 (`--provider`, `--agent`, `--role`, `--workspace`, `--profile`, `--model`, `--thinking`, `--skills-dir`, `--dry-run`, `--json`) |
| `jbs chat [--bot <slug>] [--dry-run]` | 한 줄씩 주고받는 대화와 명령 (`/model /thinking /profile /tasks /team /status /confirm /cancel /followup /new /bot /help /quit`) |
| `jbs router init\|show\|add\|remove\|test\|status\|reset-health` | 스마트 라우터 라우트 및 서킷 브레이커 상태 관리 |
| `jbs serve [--host 127.0.0.1] [--port 7878] [--ui] [--public-origin https://<host>]` | 루프백 HTTP/JSON-RPC 데몬, OpenAI/Anthropic 프록시, 서명 채널 인그레스 및 선택적 내장 UI |
| `jbs create\|list\|show\|edit\|rm` | 봇 생성, 변경, 삭제(`--avatar`, `--soul-file` 포함, 기본값은 읽기 전용). 팀 실행이 함께 삭제될 때는 `rm`이 먼저 물어보고, `--yes`를 붙이면 묻지 않음 |
| `jbs room create\|list\|post\|history\|stop` | 원자적 WAL `@mention` 핸드오프, `NO_REPLY`, 시퀀스 펜스 중단 |
| `jbs memory add\|list\|search\|stats\|compact\|forget` | 3계층 Core / FTS5 Recall / Archival 메모리 및 14일 삭제 가드 |
| `jbs channel add\|list\|show\|remove\|test\|send\|listen` | Discord & Slack 웹훅, Bot/Web API 및 로컬 폴링 브리지 |
| `jbs schedule add\|list\|show\|tick\|remove` | 크론 / 주기 / 1회성 스케줄러 (Discord/Slack 전송 지원). `list`는 작업마다 마지막 실행을, `show <id>`는 답변 전체를 보여 줍니다 |
| `jbs mcp list\|check\|call` | 봇별 MCP `tools.json` 검증, 허용 목록 확인 및 정책 게이트 기반 stdio 호출 |
| `jbs evolve status\|cua-status\|cua-eval\|kg\|skill\|jev\|code` | 자가 진화 현황, CUA 게이트 상태/평가, KG/온톨로지 스냅샷, 스킬 HITL 원장, JEV 상태, 코드 인덱스 |
| `jbs orch status\|backends [--json]` | 독립 실행 네이티브 오케스트레이션 백엔드 (`tmux` → `headless`) |
| `jbs import [--source <dir>] [--dry-run]` | 시크릿 마스킹 이식형 봇 디렉터리 가져오기 (`SOUL.md`, `MEMORY.md`, `bot.json`) |
| `jbs policy verify [--json]` | 순수 Rust 정책 미러 자체 검증 실행 |

---

## 아키텍처 및 기능

![JeoBts의 구조: 터미널, 웹 화면, 채널, 다른 프로그램이 Rust 코어를 사용하고, 모든 동작은 규칙을 거치며, 데이터는 로컬 데이터베이스 두 개에 남습니다](./docs/assets/diagram-architecture.ko.svg)

- **경량 11-크레이트 zero-`unsafe` Rust 2021 워크스페이스** (MSRV `1.87`): 전체 크레이트 `#![forbid(unsafe_code)]`, `tokio`/`reqwest`/`hyper`/`clap` 없는 동기 스택, SQLite WAL(`state.db` v11 + 분리된 `kg.db` v1, `busy_timeout = 10000` 선적용) 및 최외곽 `BEGIN IMMEDIATE` 쓰기 트랜잭션.
- **봇 팀**: Rust 코드가 봇을 고르고 권한을 확인하며, 모든 단계를 데이터베이스에 저장하므로 다시 시작해도 실행이 이어집니다. 계획과 봇의 답변은 신뢰하지 않는 텍스트로 다루며, 이 텍스트로는 권한을 얻을 수 없습니다. 팀 작업은 모든 실행을 합쳐 한 번에 3개까지만 실행하고, 작업 슬롯 4개 중 하나는 직접 대화를 위해 비워 둡니다.
- **토큰 최적화 및 3계층 메모리 (`jeo-skills` 참고)**: `SKILL.toon`(`1536 B` 상한) 우선 로드, 상위 `3`개 어휘 라우팅(`6144`자) 및 일상 대화 기권(`0`개 주입), 정적→동적 프롬프트 캐시 순서(`persona → core → skills → recall → group-room`), `ask --json`의 `PromptBudgetStats` 텔레메트리.
- **보안 특징**: `READONLY_BOT_TOOLS = ["read", "find", "search", "ls", "jeox"]` 엄격 교집합, `build_bot_child_env` 화이트리스트(메신저 토큰, `LD_*`/`DYLD_*`/`NODE_OPTIONS`, 호스트 시크릿 제거), 명시적 argv + `0600` RAII `--system-prompt-file` 기반 `claude-cli` 실행, 환경 변수 이름 전용 시크릿(`0600`/`0700`), SSRF 호스트 핀닝, 채널 사용자와 도구를 가진 에이전트의 대화 차단, 모델 경로만 여는 프록시 키, 허용 동작이 정해진 연결 기기, 상수 시간 bearer/`x-api-key` 검증 및 `Origin` + 세션별 `X-Jeo-Csrf-Token` CSRF 차단, 기본 비활성 옵트인 CUA 위험 정책(`P0 enforce` 아래 `100%` `Receipt v2`).
- **Rattle 정책 패리티 현황 (정직한 고지)**: `rattle/`의 6개 명세 크레이트(`policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`, `task_fsm`, `skill_lifecycle_fsm`)는 [`anthropics/rattle`](https://github.com/anthropics/rattle) 커밋 `3237c1496bb7566637d2bacf51c67d8c984d4e56`(`Apache-2.0`, 리서치 프리뷰)에 고정되어 있습니다. 업스트림 Rattle 컴파일러는 **x86-64 Linux, AVX2, 32 GiB RAM, Bazel**이 필요하므로 Apple Silicon(`arm64`) macOS에서는 **`rattle`/`antt` 컴파일러로 증명을 실행하지 않았습니다**(`rattleCompilerExecuted: false`). 대신 `node scripts/check-rattle-parity.mjs`(`182`개 상수/시그니처 + `36`개 `task_fsm` 상태 전이 + `9`개 `room_fsm` `SessionStatus` 전이 + `61`개 `.antt` 명세 상수 정적 패리티 검사)와 `cargo test --workspace`, `jbs policy verify`를 통과합니다. 상세 절차: [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md).

<details>
<summary>크레이트 및 <code>jeo-code</code> 구조 매핑</summary>

| `jeo-code` 경로 | `JeoBts` 크레이트 | 역할 |
|---|---|---|
| `src/types/` | `crates/jeo-bot-types` | 공용 도메인 타입 (`BotConfig`, `TeamConfigFile`, `AccessMode`, `RoomState`, `ScheduleRule`, `AuditEvent`, `CuaRiskDecision`, `McpServerConfig`) |
| `src/bots/rooms.ts`, `runner.ts`, `redact.ts`, `scheduler*.ts`, `src/agent/cua/risk-policy.ts` | `crates/jeo-bot-policy` | `rattle/crates/*` 순수 Rust 미러 (zero `unsafe`): 도구 게이트, 룸 `@mention` FSM, 엄격 환경 필터, 시크릿 마스킹, 크론 FSM, 스킬 라이프사이클 FSM, CUA 위험 정책, SHA-256/HMAC |
| `src/bots/state-db.ts`, `store.ts`, `packages/jeo-mem/` | `crates/jeo-bot-store` | SQLite WAL + FTS5 메모리, 14일 SHA-256 삭제 가드, `BEGIN IMMEDIATE` 트랜잭션, 봇 레지스트리(`0700`/`0600`), 감사 로그 |
| — (자가진화 · JEV) | `crates/jeo-bot-jev` | 선택적 로컬 JEV HTTP 클라이언트(`qev-gateway`, `bge-m3`, `bge-reranker-v2-m3`), 우선순위 벌크헤드, 서킷 브레이커, RTK 압축기, 유휴 전용 P2 평가 러너(`rusqlite` 없음) |
| — (자가진화 · JEV) | `crates/jeo-bot-kg` | 분리된 `kg.db` v1(`max_page_count = 65536`), 연속 온톨로지·Ring-16 스냅샷, 스킬 HITL 원장, 코드 인덱스, 리콜/섀도우 테이블(`ureq` 없음, 트리거 전용 FTS) |
| `src/ai/`, `src/auth/` | `crates/jeo-bot-ai` | `ureq` + `rustls` 라우터(Anthropic, OpenAI, Gemini, OpenRouter, Ollama, llama.cpp, vLLM), 격리된 CLI 에이전트 어댑터, 오프라인 목 모드 |
| `src/mcp/`, `src/bots/mcp-*` | `crates/jeo-bot-mcp` | 봇별 `tools.json` 검증, JSON-RPC 2.0 stdio/HTTP 전송, 허용 목록 필터, 선택적 `open-ontologies` 브리지 |
| `src/agent/`, `src/prompts/`, `src/skills/` | `crates/jeo-bot-agent` | `SOUL.md` + Core `MEMORY.md` + FTS5 Recall + `SKILL.toon`/`SKILL.md` 라우팅, 팀에서 일할 봇 선택, 펜스 이스케이프, 루프 가드, 도구/CUA 게이트 |
| `src/bots/`, `src/bot/`, `src/messenger/` | `crates/jeo-bot-bots` | `ask`, `TaskExecutor`, 팀 실행, 원자적 WAL 룸 핸드오프, 격리 자식 환경, 스케줄러 틱, Discord/Slack 채널, 자가진화 허브, 시크릿 마스킹 `import` |
| `src/orch/`, `src/server/` | `crates/jeo-bot-orch` | 독립 실행 네이티브 백엔드 리졸버(`tmux` → `headless`), 루프백 HTTP/JSON-RPC 데몬, 호환 프록시, 내장 웹 대시보드 + SSE 실시간 동기화, 연결한 기기, 백그라운드 서비스 파일 |
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `jbs` 바이너리 + `ratatui`/`crossterm` TUI(`Ctrl+M`, `Ctrl+T`, `NeedsConfirm` 수신함) + plain/비-TTY REPL 폴백 + `team` / `ui` / `service` / `evolve` / `tasks` / `mcp call` |

</details>

---

## 검증 벤치마크

상세 수치 표, 측정 방법론, 교차 리뷰 항목별 추적표는 **[`docs/EVALUATION.ko.md`](./docs/EVALUATION.ko.md)**(영문: **[`docs/EVALUATION.md`](./docs/EVALUATION.md)**)에서 확인할 수 있습니다.

| 지표 | 검증 결과 |
|---|---|
| Claude 실연동 `ask` (`claude-opus-5-6`) | **2.2초**, `dry_run: false`, 정답 확인 |
| 2-봇 룸 실연동 `room post` (`@mention` 핸드오프) | **10.9초**, 봇 응답 3건, 핸드오프 4건 (3 `done`, 1 `quiet`), 최대 hop 2 |
| 토큰 절감률 (`SKILL.toon` + Top-K + 기권) | 실연동 **96%** (`3,911 → 147`), 다중 스킬 **97%** (`4,942 → 121`), 기권 **99%** (`4,906 → 49`) |
| 멀티 프로세스 SQLite 동시성 (동일 룸 `40p`) | **`0/40` 실패, 고착 0건** (기존 `24/40` 실패에서 개선) |
| 멀티 프로세스 SQLite 동시성 (개별 룸 `10p × 10`) | **`0/100` 실패, locked 0건** (기존 `64/100` 실패에서 개선) |
| Round 3 검증 및 Pass 2c | **PASS** (`0C / 0H`); Claude 실연동 `ask` **2.62초** (**97%** 절감), Slack ACK **15–19 ms** / 응답 **6.8초**, `84` 버스트 (`72` 수락 + `12` `503`), `40×5` **`0/200`**; `M1` **`v0.2.0`에서 종결** |
| 스마트 라우터 & 호환 프록시 (`v0.3.0`) | 라이브 `ask --provider router` **2.3초**, OpenAI/Anthropic 2턴 프록시 **2.3초**, 무응답 기본 라우트 폴백 **3.0초**(HTTP) / **5.2초**(`claude-cli`) |
| `0.0.4` 정적 Rattle 패리티 검사 (증명은 실행하지 않음) | `6`개 Rattle 크레이트, **`182`개 상수/시그니처 + `36`개 `task_fsm` 전이 + `9`개 `room_fsm` `SessionStatus` 전이 + `61`개 `.antt` 명세 상수** (`rattleCompilerExecuted: false`) |

---

## 문서

- [`docs/TEAM.ko.md`](./docs/TEAM.ko.md) · [`docs/TEAM.md`](./docs/TEAM.md)
- [`docs/HOSTING.ko.md`](./docs/HOSTING.ko.md) · [`docs/HOSTING.md`](./docs/HOSTING.md)
- [`docs/TUI.ko.md`](./docs/TUI.ko.md) · [`docs/TUI.md`](./docs/TUI.md)
- [`docs/WEB_UI.ko.md`](./docs/WEB_UI.ko.md) · [`docs/WEB_UI.md`](./docs/WEB_UI.md)
- [`docs/SELF_EVOLVING.ko.md`](./docs/SELF_EVOLVING.ko.md) · [`docs/SELF_EVOLVING.md`](./docs/SELF_EVOLVING.md)
- [`docs/ROUTER.ko.md`](./docs/ROUTER.ko.md) · [`docs/ROUTER.md`](./docs/ROUTER.md)
- [`docs/CHANNELS.ko.md`](./docs/CHANNELS.ko.md) · [`docs/CHANNELS.md`](./docs/CHANNELS.md)
- [`docs/EVALUATION.ko.md`](./docs/EVALUATION.ko.md) · [`docs/EVALUATION.md`](./docs/EVALUATION.md)
- [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md)
- [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md)
- [`docs/NPM_RELEASE.md`](./docs/NPM_RELEASE.md)
- [`CHANGELOG.md`](./CHANGELOG.md)
- [`NOTICE`](./NOTICE) · [`LICENSE`](./LICENSE)
