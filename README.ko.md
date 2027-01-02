<p align="center">
  <img src="./docs/assets/jeobts-hero.webp" alt="파스텔 색의 둥글고 귀여운 봇 여덟과 JeoBts 글자. 동그란 안경을 쓴 작은 빨간 가재 제오가 손을 흔듭니다" width="100%" />
</p>

<h1 align="center">JeoBts</h1>

<p align="center">
  <strong>내 컴퓨터에서 일하는 AI 봇 팀. 브라우저, 휴대폰, 터미널에서 씁니다.</strong>
</p>

<p align="center">
  <a href="./README.md">English</a> · <a href="./README.ko.md">한국어</a>
</p>

<p align="center">
  <a href="#소개">소개</a> · <a href="#한-화면">한 화면</a> · <a href="#휴대폰에서-쓰기">휴대폰에서 쓰기</a> · <a href="#설치">설치</a> · <a href="#봇-팀">봇 팀</a> · <a href="#안전">안전</a> · <a href="#명령어">명령어</a> · <a href="#구조">구조</a> · <a href="#문서">문서</a>
</p>

## 소개

JeoBts(**Jeo Bots**의 줄임말, 명령어 `jbs`)는 내 컴퓨터에서 AI 봇을 실행하는 로컬 에이전트 오케스트레이터입니다. 봇마다 성격, 기억, 권한이 따로 있으며, 봇 하나가 다른 봇들을 팀으로 이끌 수 있습니다.

- **라우터와 워커 두 가지 역할**: 요청과 작업에 맞는 AI·모델·봇을 배분(폴백 포함)하는 **라우터** 역할과, 로그인된 CLI·API 키·로컬 모델로 실제 작업을 수행하는 **워커** 역할을 함께 수행합니다.
- **팀 단위 설정과 워크스페이스별 봇 관리**: 팀 단위 설정과 워크스페이스별 봇 관리로 프로젝트·도메인마다 역할, 권한, 스킬, 기억을 특화할 수 있습니다.
- **수정 적용까지 되는 시각화 모니터링(관제)**: 로그, 동작 이력, 문제점을 추적·시각화하고, 모니터링 화면을 관제탑처럼 사용해 바로 수정·적용할 수 있습니다.
- **메신저처럼 말을 겁니다**: 브라우저, 휴대폰, 터미널에서, 또는 Slack과 Discord에서 봇과 대화합니다.
- **이미 쓰는 AI를 그대로 씁니다**: 로그인해 둔 `claude`, `codex`, `agy` 같은 프로그램, API 키, Ollama처럼 내 컴퓨터에서 도는 모델을 쓸 수 있습니다. 첫 번째 AI가 답하지 않으면 다른 AI로 넘어갈 수 있습니다.
- **데이터는 내 컴퓨터에 있습니다**: 봇, 설정, 기억, 대화는 `~/.jeobts` 폴더에 남습니다. 고른 AI에는 보낸 메시지와 관련 기억처럼 답변에 필요한 내용만 전달됩니다.
- **결정은 내가 합니다**: 새 봇은 읽기만 할 수 있습니다. 봇은 파일을 바꾸기 전에 먼저 묻습니다.

`0.0.6`에서 새로워진 점: 브라우저 CDP CUA 드라이버와 크로스 OS 샌드박스, `jeo-bot-plugins` 크레이트, 3계층 봇 오케스트레이션 및 이시제 중앙 온톨로지(`kg.db` v2), 폐쇄 루프 스킬 증류·검증, 원격 PC 컴패니언 링크, L0–L3 점진적 신뢰 사다리와 델타 승인 카드(`state.db` v18)가 추가되었습니다. 전체 목록은 [`CHANGELOG.md`](./CHANGELOG.md)에 있습니다.

## 한 화면

`jbs ui`로 JeoBts를 시작하고, 터미널에 나온 주소를 브라우저에서 엽니다. 화면은 하나입니다. 왼쪽에 **대화** 목록이 있고 그 옆에 대화가 있습니다. 나머지는 모두 대화 위에 열리고, 뒤로 가면 대화로 돌아옵니다.

![JeoBts에서 톡에게 메시지를 보내면 답이 오고, + 메뉴에서 작은 i를 누르면 말풍선 설명이 열립니다](./docs/assets/ui-chat.gif)

*이 문서의 녹화 화면에서는 실제 AI 대신 시험용 프로그램이 답을 썼습니다. 실제 AI의 답은 이와 다릅니다.*

- **쓰기**: 아래 입력란에 적고 `Enter`를 누릅니다. 휴대폰에서는 화살표 버튼으로 보냅니다.
- **질문에 답하기**: 봇이 승인을 받아야 할 때는 그 메시지에 바로 질문이 나옵니다. **요청대로 진행**이나 **이 작업만 취소**를 고릅니다. 대부분의 질문에는 **바꾸지 않고 시험만 하기**도 있습니다.
- **입력란 옆의 `+`**: 모델, 생각하는 시간, 프로젝트 폴더를 고릅니다. **시작하기 전에 묻기**와 **시험만 하기**도 여기에 있습니다.
- **목록 위의 `+`**: **새 단체 대화**, **봇 추가**, **Slack · Discord 연결**을 고릅니다.
- **목록 아래**: **활동**(모든 작업과 내 답을 기다리는 일), **휴대폰에서 쓰기**, **설정**이 있습니다.
- **작은 "i"**: 더 알고 싶을 때 누르면 설명이 말풍선으로 나옵니다.

화면은 한국어와 영어로, 밝은 색이나 어두운 색으로 볼 수 있습니다. 화면의 모든 부분은 [`docs/WEB_UI.ko.md`](./docs/WEB_UI.ko.md)에서 설명합니다.

## 휴대폰에서 쓰기

<p align="center">
  <img src="./docs/assets/jeobts-phone.webp" alt="휴대폰 화면 밖으로 몸을 내밀고 손을 흔드는 가재 제오. 하트가 달린 점선이 휴대폰과 노트북을 잇습니다" width="560" />
</p>

JeoBts는 계속 컴퓨터에서 실행됩니다. 휴대폰에서는 [Tailscale](https://tailscale.com/)을 통해 같은 화면을 엽니다. Tailscale은 내 기기끼리만 연결하는 비공개 통로입니다.

1. 이 컴퓨터와 휴대폰에 [Tailscale](https://tailscale.com/download)을 설치하고, 양쪽에서 같은 계정으로 로그인합니다.
2. JeoBts 화면에서 **휴대폰에서 쓰기**를 누르고 **내 휴대폰 연결**을 누릅니다. Tailscale에서 더 할 일이 있으면 화면에 나옵니다. JeoBts가 실행 중일 때 터미널에서 `jbs mobile`을 실행해도 됩니다.
3. 휴대폰 카메라로 QR 코드를 스캔합니다. iPhone에서는 먼저 **홈 화면에 추가**와 **여기서 바로 열기** 가운데 하나를 고릅니다.

![휴대폰 연결: 버튼 하나로 QR 코드가 나오고, 연결된 휴대폰이 기기 목록에 나타납니다](./docs/assets/ui-phone.gif)

- **코드는 한 번만, 5분 동안 쓸 수 있습니다.** 그 뒤에는 새 코드가 나옵니다. 연결한 휴대폰은 30일 동안 로그인이 유지됩니다.
- **휴대폰에서 할 수 있는 일**: 모든 대화를 읽고, 작업을 시작하거나 멈추고, **파일 변경을 포함한** 작업을 승인합니다. Slack과 Discord에 글을 올리거나 설정, 봇, 로그인을 바꿀 수는 없습니다. 폴더는 봇에 이미 지정된 것만 쓸 수 있습니다.
- **컴퓨터 이름이 공개됩니다**: 모든 보안 웹사이트처럼 `my-mac.example.ts.net` 같은 이름이 공개 목록에 기록됩니다. 되돌릴 수 없습니다. 이 이름만으로는 아무도 JeoBts를 열 수 없습니다.
- **컴퓨터가 켜져 있어야 합니다.** `jbs service install`을 실행하면 터미널 창을 닫아도 JeoBts가 계속 실행되고, 로그인할 때마다 자동으로 시작됩니다.

모든 순서, 다른 연결 방법, 문제가 생겼을 때의 해결 방법은 [`docs/HOSTING.ko.md`](./docs/HOSTING.ko.md)에 있습니다.

## 설치

아래 방법 중 하나를 고르세요. 어느 방법이든 `jbs`, `jb`, `jeobts` 명령이 설치됩니다.

### 설치 프로그램

| 시스템 | 내려받기 |
|---|---|
| macOS (Apple Silicon, Intel) | [jeobts-macos.pkg](https://github.com/akillness/jeoBts/releases/latest/download/jeobts-macos.pkg) |
| Windows (x64, ARM64) | [jeobts-windows-setup.exe](https://github.com/akillness/jeoBts/releases/latest/download/jeobts-windows-setup.exe) |
| Debian, Ubuntu | [x64 .deb](https://github.com/akillness/jeoBts/releases/latest/download/jeobts-linux-x64.deb) 또는 [arm64 .deb](https://github.com/akillness/jeoBts/releases/latest/download/jeobts-linux-arm64.deb) |
| 그 밖의 Linux (glibc 2.35 이상) | [x64 .tar.gz](https://github.com/akillness/jeoBts/releases/latest/download/jeobts-linux-x64.tar.gz) 또는 [arm64 .tar.gz](https://github.com/akillness/jeoBts/releases/latest/download/jeobts-linux-arm64.tar.gz) |

아직 서명되지 않은 설치 프로그램이라 처음 열 때 시스템이 확인을 요청합니다.

- **macOS**: 시스템 설정 > 개인정보 보호 및 보안 > "그래도 열기"
- **Windows**: "추가 정보" > "실행"

### 스크립트

macOS와 Linux:

```bash
curl -fsSL https://github.com/akillness/jeoBts/releases/latest/download/install.sh | sh
```

Windows PowerShell:

```powershell
irm https://github.com/akillness/jeoBts/releases/latest/download/install.ps1 | iex
```

스크립트는 내려받은 파일의 SHA-256을 확인하고 `~/.jeobts/bin`에 설치한 뒤, PATH에 추가할 명령을 보여 줍니다. Bun이나 Node.js는 필요 없습니다.

### Bun 또는 npm

```bash
bun add -g https://github.com/akillness/jeoBts/releases/download/v0.0.6/jeobts-0.0.6.tgz
```

`jbs`를 처음 실행하면 시스템에 맞는 프로그램을 한 번만 내려받고 SHA-256을 확인합니다. 이 패키지에는 `postinstall` 스크립트가 없습니다. Node.js 20 이상이 있으면 같은 주소로 `npm install -g`를 써도 됩니다.

**Node.js가 없는 macOS와 Linux:** 아래 명령을 한 번 실행하기 전에는 `jbs`가 "node: No such file or directory" 오류로 멈춥니다. 업데이트할 때마다 다시 실행하세요. 두 옵션은 Bun이 현재 폴더의 `.env`와 `bunfig.toml`을 읽지 않게 합니다.

```bash
bun --env-file=/dev/null --config=/dev/null ~/.bun/bin/jbs --version
```

**Node.js가 없는 Windows:** 설치 프로그램이나 스크립트를 쓰세요. Windows에서는 `jbs`를 실행하는 폴더마다 Bun이 이 두 파일을 읽습니다.

### 소스에서 설치

Rust 1.87 이상이 필요합니다.

```bash
git clone https://github.com/akillness/jeoBts.git
cd jeo-bot
cargo install --path crates/jeo-bot-cli   # ~/.cargo/bin에 jbs 설치
```

방법별 순서는 [업데이트와 삭제](./docs/CLI.ko.md#업데이트와-삭제)에 있습니다. `~/.jeobts`에 있는 봇, 설정, 기억은 그대로 남습니다.

### 처음 시작하기

```bash
jbs ui
```

터미널에 나온 주소를 열고, 그 아래에 나온 토큰으로 로그인합니다. **시작하기**가 세 단계를 안내합니다.

1. **AI 연결하기**: **AI 고르기**를 누르고, 하나를 열어 안내대로 연결합니다.
2. **기본 봇 추가하기**: **봇 고르기**를 누르고 **고른 봇 추가 (8)** 버튼을 누릅니다. 그러면 **팀** 화면이 열립니다. **팀 사용**을 켜고 **저장**을 누릅니다.
3. **제오에게 말 걸기**: **대화 열기**를 누르고 필요한 일을 적습니다.

AI를 연결하기 전에는 봇이 답할 수 없습니다. `jbs doctor`를 실행하면 무엇이 준비되었는지 나옵니다. 터미널이 편하면 [터미널에서 처음 시작하기](./docs/CLI.ko.md#터미널에서-처음-시작하기)를 따라 하세요.

## 봇 팀

![한 줄로 선 봇 여덟. 왼쪽부터 픽셀, 누비, 달칵, 톡, 작은 단상 위의 제오, 꼼, 재깍, 메모입니다](./docs/assets/jeobts-team.webp)

대표 봇 하나에게만 말하면 됩니다. 대표 봇은 간단한 일에는 직접 답하고, 한 가지 일은 가장 잘 맞는 봇에게 넘기고, 큰 요청은 여러 부분으로 나눕니다. 봇들은 가능한 일을 동시에 처리하고, 답변은 마지막에 하나로 정리되어 옵니다.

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

예를 들어 제오에게 이렇게 적습니다.

```text
새 메모 앱으로 옮기는 일을 도와주세요:
1. 작은 팀에 맞는 메모 앱 세 가지 비교하기
2. 다음 주 전환 계획 세우기
3. 팀에 알리는 친근한 이메일 쓰기
```

누비가 앱을 비교하고, 재깍이 전환 과정을 날짜와 단계로 정리하고, 톡이 이메일 초안을 씁니다. 제오는 세 결과를 답변 하나로 합칩니다. 답변 아래의 **봇 3개가 도왔습니다**를 누르면 처리 과정이 나옵니다. 요청을 어떻게 나눌지는 제오가 정하므로 이 예와 다르게 나뉠 수 있습니다.

![제오가 부탁 하나를 봇 셋에게 나누어 맡기고 답 하나로 정리합니다. 처리 과정에서는 봇마다 무엇을 했는지 볼 수 있습니다](./docs/assets/ui-team.gif)

- 모두 일반 봇입니다. 바꾸거나 일시정지하거나 삭제할 수 있고, 직접 만든 봇을 팀에 추가할 수도 있습니다.
- 처음에는 읽기만 할 수 있습니다. 파일 변경을 허용한 봇도 그런 일을 맡을 때마다 내 승인을 기다립니다.
- 누가 어떤 일을 맡을지는 단어 규칙과 내가 정한 규칙으로 결정합니다. 내 컴퓨터에서 도는 도우미 [JEV](./docs/SELF_EVOLVING.ko.md)가 고르는 일을 도울 수도 있습니다. JEV는 없어도 됩니다.

규칙, 그룹, 모든 설정은 [`docs/TEAM.ko.md`](./docs/TEAM.ko.md)에서 설명합니다.

## 안전

- **나만 들어올 수 있습니다.** 휴대폰이나 터널을 연결하기 전에는 이 컴퓨터에서만 화면이 열립니다. 누구든 로그인해야 합니다.
- **권한은 단계별로 줍니다.** 새 봇은 읽기만 합니다. 파일 변경을 허용해도 내가 고른 폴더에서만 바꾸고, 시작하기 전에 묻습니다. 터미널에서 전체 권한을 준 봇만 터미널에서 이 질문을 건너뛸 수 있습니다.
- **무엇을 승인하는지 보입니다.** 질문에는 작업 내용이 모두 나옵니다. 터미널에서는 같은 답에 번호가 있습니다: `jbs tasks confirm <id> 1` ([1] = 요청대로 진행).
- **모르는 사람은 도구를 쓸 수 없습니다.** Slack과 Discord에서 쓴 글에는 도구를 쓸 수 없는 AI로만 답합니다.
- **글로는 권한을 얻을 수 없습니다.** 봇이나 다른 사람, 문서가 무엇을 쓰든 봇이 할 수 있는 일은 늘어나지 않습니다.
- **키는 이 컴퓨터에만 있습니다.** 한 번 저장한 키는 다시 표시되지 않습니다. Slack과 Discord는 환경 변수 이름만 저장하며, 봇이 실행하는 에이전트에는 그 토큰을 넘기지 않습니다.
- **화면을 조작하지 않습니다.** 브라우저와 화면 조작은 꺼져 있고, 이 버전에는 조작하는 드라이버도 없습니다. 그런 동작을 검사할 규칙만 있습니다.

## 명령어

화면을 쓰는 데는 `jbs ui`면 충분합니다. 자주 쓰는 명령은 다음과 같습니다.

| 명령어 | 하는 일 |
|---|---|
| `jbs ui` | JeoBts를 시작하고 화면 주소를 보여 줍니다 |
| `jbs mobile` | QR 코드로 휴대폰을 연결합니다. `jbs mobile off`는 접속을 끊습니다 |
| `jbs service install` | JeoBts를 백그라운드에서 계속 실행하고 로그인할 때마다 시작합니다 |
| `jbs` | 터미널에서 대화합니다. 옆에 작업 목록이 있습니다 |
| `jbs ask <bot> "<text>"` | 한 번 묻고 답을 받습니다. `--dry-run`은 AI 없이 시험합니다 |
| `jbs login` | AI를 연결합니다: 로그인, 키 입력, 로컬 모델 |
| `jbs provider list` | 준비된 AI를 보여 줍니다 |
| `jbs doctor` | 설치와 연결 상태를 점검합니다 |
| `jbs list`, `jbs create`, `jbs edit`, `jbs rm` | 봇을 보고, 만들고, 바꾸고, 삭제합니다 |
| `jbs team run "<text>"` | 팀에게 일을 맡깁니다 |
| `jbs tasks list`, `jbs tasks confirm <id> 1`, `jbs tasks cancel <id>` | 작업을 보고, 질문에 답하고, 작업을 멈춥니다 |
| `jbs code "<text>"` | 코딩 에이전트가 현재 폴더에서 일합니다. `--confirm-owner`를 붙여야 시작합니다 |
| `jbs schedule add` | 봇이 정해진 시간에 일하게 합니다 |
| `jbs channel add` | Slack이나 Discord를 연결합니다 |
| `jbs serve` | 다른 프로그램이 내 AI를 OpenAI나 Anthropic API처럼 쓰게 합니다 |

`jbs --help`를 실행하면 모든 명령이 나옵니다. 명령과 옵션은 [`docs/CLI.ko.md`](./docs/CLI.ko.md)에 하는 일별로 정리되어 있습니다.

## 구조

![JeoBts의 구조: 터미널, 웹 화면, 채널, 다른 프로그램이 Rust 코어를 사용하고, 모든 동작은 규칙을 거치며, 데이터는 로컬 데이터베이스 두 개에 남습니다](./docs/assets/diagram-architecture.ko.svg)

JeoBts는 `unsafe` 코드 없이 Rust로 만든 프로그램 하나입니다. 웹 화면도 이 프로그램에 들어 있고, 다른 서버에서 아무것도 불러오지 않습니다. 화면, 터미널, 백그라운드 서비스는 같은 데이터를 씁니다. `state.db`에는 대화와 작업이, `kg.db`에는 봇이 배운 내용이 있습니다. 11개 크레이트는 [`docs/ARCHITECTURE.md`](./docs/ARCHITECTURE.md)(영문)에서 설명합니다.

<details>
<summary>JeoBts는 <code>jeo-code</code>의 구조를 따릅니다: 어느 부분이 어느 크레이트인지</summary>

| [`jeo-code`](https://github.com/akillness/jeo-code) | 크레이트 | 하는 일 |
|---|---|---|
| `src/types/` | `crates/jeo-bot-types` | 함께 쓰는 데이터 타입 |
| `src/bots/rooms.ts`, `runner.ts`, `redact.ts`, `scheduler*.ts`, `src/agent/cua/risk-policy.ts` | `crates/jeo-bot-policy` | `rattle/crates/*`의 Rust 미러: 권한, 단체 대화, 비밀 값, 예약, 스킬, 화면 조작 |
| `src/bots/state-db.ts`, `store.ts`, `packages/jeo-mem/` | `crates/jeo-bot-store` | 데이터베이스, 기억, 봇 폴더, 기록 |
| (새로 추가) | `crates/jeo-bot-jev` | 선택 사항인 도우미 JEV의 클라이언트 |
| (새로 추가) | `crates/jeo-bot-kg` | `kg.db`: 배운 내용, 버전, 스킬, 코드 색인 |
| `src/ai/`, `src/auth/` | `crates/jeo-bot-ai` | AI 연결, 로그인, 라우터 |
| `src/mcp/`, `src/bots/mcp-*` | `crates/jeo-bot-mcp` | 봇의 MCP 도구 |
| `src/agent/`, `src/prompts/`, `src/skills/` | `crates/jeo-bot-agent` | 프롬프트, 스킬, 팀에서 일할 봇 선택, 한도 |
| `src/bots/`, `src/bot/`, `src/messenger/` | `crates/jeo-bot-bots` | 작업, 팀, 단체 대화, 예약, Slack과 Discord |
| `src/orch/`, `src/server/` | `crates/jeo-bot-orch` | 웹 화면, 기기, 다른 프로그램용 API, 백그라운드 서비스 |
| `src/cli/`, `src/commands/`, `src/tui/` | `crates/jeo-bot-cli` | `jbs` 명령과 터미널 화면 |

</details>

**Rattle에 대해**: 같은 규칙을 증명용 언어 [Rattle](https://github.com/anthropics/rattle)로도 적어 두었습니다. 크레이트는 `policy_gate`, `room_fsm`, `env_filter`, `scheduler_fsm`, `task_fsm`, `skill_lifecycle_fsm` 6개입니다. Rattle 컴파일러는 x86-64 Linux가 필요해서 이 증명은 컴파일러로 **검사하지 않았습니다**(`rattleCompilerExecuted: false`). 스크립트가 상수와 시그니처 `182`개, 작업 상태 전이 `36`개, 세션 상태 전이 `9`개, 그 밖의 상수 `61`개를 Rust 코드와 비교할 뿐이며, Rust 테스트가 같은 규칙을 실행합니다. 자세한 내용은 [`docs/RATTLE_VERIFICATION.md`](./docs/RATTLE_VERIFICATION.md)(영문)에 있습니다.

**측정한 수치**: 실제 Claude 계정에 질문 하나를 보냈을 때 2.2초가 걸렸습니다. 요청 하나에서 짧은 스킬 파일은 프롬프트를 약 96% 줄였습니다(글 길이로 추정한 값). AI 없이 한 시험에서, 프로세스 40개가 동시에 한 단체 대화에 글을 썼을 때 실패는 없었습니다. 모두 이전 버전에서 한 번씩 해 본 시험입니다. 측정 방법과 이 수치로 알 수 없는 점은 [`docs/EVALUATION.ko.md`](./docs/EVALUATION.ko.md)에 있습니다.

## 문서

| 문서 | 내용 |
|---|---|
| [WEB_UI](./docs/WEB_UI.ko.md) ([English](./docs/WEB_UI.md)) | 화면의 모든 부분 |
| [HOSTING](./docs/HOSTING.ko.md) ([English](./docs/HOSTING.md)) | 휴대폰, 다른 컴퓨터, 백그라운드 서비스 |
| [TEAM](./docs/TEAM.ko.md) ([English](./docs/TEAM.md)) | 봇 팀과 그 규칙, 설정 |
| [CLI](./docs/CLI.ko.md) ([English](./docs/CLI.md)) | 하는 일별로 정리한 모든 명령 |
| [TUI](./docs/TUI.ko.md) ([English](./docs/TUI.md)) | 터미널 화면의 단축키와 명령 |
| [CHANNELS](./docs/CHANNELS.ko.md) ([English](./docs/CHANNELS.md)) | Slack과 Discord |
| [ROUTER](./docs/ROUTER.ko.md) ([English](./docs/ROUTER.md)) | AI를 고르는 방법, 다른 프로그램용 API |
| [SELF_EVOLVING](./docs/SELF_EVOLVING.ko.md) ([English](./docs/SELF_EVOLVING.md)) | 스킬, 배운 내용, JEV, 화면 조작 규칙 |
| [EVALUATION](./docs/EVALUATION.ko.md) ([English](./docs/EVALUATION.md)) | 측정 결과와 그 한계 |
| [ARCHITECTURE](./docs/ARCHITECTURE.md), [RATTLE_VERIFICATION](./docs/RATTLE_VERIFICATION.md), [NPM_RELEASE](./docs/NPM_RELEASE.md) | 개발자용 (영문) |

바뀐 점: [`CHANGELOG.md`](./CHANGELOG.md). 라이선스: [`LICENSE`](./LICENSE), [`NOTICE`](./NOTICE).
