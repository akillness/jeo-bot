# JeoBts 명령어 (`jbs`)

[English](./CLI.md) · [한국어](./CLI.ko.md)

JeoBts가 터미널에서 할 수 있는 모든 일을 목적별로 정리했습니다. 브라우저 화면만 쓴다면 `jbs ui`면 충분합니다.

![터미널에서 기본 팀을 설치하고 켠 뒤, 시험 실행을 해 보고 휴대폰 연결 상태를 확인합니다](./assets/cli-workflow.gif)

- [알아 두기](#알아-두기)
- [터미널에서 처음 시작하기](#터미널에서-처음-시작하기)
- [봇과 대화하기](#봇과-대화하기)
- [화면, 휴대폰, 백그라운드](#화면-휴대폰-백그라운드)
- [실행 중이거나 기다리는 작업](#실행-중이거나-기다리는-작업)
- [봇](#봇)
- [봇 팀](#봇-팀)
- [AI 계정과 모델](#ai-계정과-모델)
- [파일 작업](#파일-작업)
- [단체 대화](#단체-대화)
- [기억](#기억)
- [정해진 시간에 실행](#정해진-시간에-실행)
- [Slack과 Discord](#slack과-discord)
- [다른 프로그램의 도구 (MCP)](#다른-프로그램의-도구-mcp)
- [다른 프로그램에서 내 AI 쓰기](#다른-프로그램에서-내-ai-쓰기)
- [스킬, 배운 내용, JEV, 화면 조작](#스킬-배운-내용-jev-화면-조작)
- [점검과 가져오기](#점검과-가져오기)
- [설치, 업데이트, 삭제](#설치-업데이트-삭제)

## 알아 두기

- `jbs`, `jb`, `jeobts`는 같은 명령입니다.
- `jbs --help`는 모든 명령을, `jbs <command> --help`는 그 명령의 모든 옵션을 보여 줍니다. 예를 들어 `jbs room post --help`처럼 씁니다. 도움말은 영어로 나오고, 자세한 설명은 이 문서에 있습니다.
- `<bot>`에는 `jeo`처럼 짧은 봇 이름을 적습니다. `@jeo`라고 써도 됩니다. `jbs list`의 첫 번째 칸에 나옵니다.
- 문장은 따옴표로 묶습니다: `jbs ask jeo "오늘 계획을 세워 줘"`. 붙여 넣은 목록처럼 `-`로 시작해도 됩니다. `--` 뒤에 오는 내용은 옵션으로 보지 않습니다.
- `--json`을 붙이면 스크립트에서 쓰기 좋은 형태로 나옵니다. 거의 모든 명령에서 쓸 수 있습니다.
- `--dry-run`은 시험입니다. AI에게 묻지 않습니다. 봇의 답은 `[dry-run:`으로 시작하는 예시 문구이고, 팀 실행은 시험이었다고만 알려 줍니다.
- 명령이 잘 끝나면 종료 코드는 0입니다. 문제가 있으면 1이고 무엇이 잘못되었는지 한 줄로 나옵니다.
- AI 키는 옵션으로 받지 않습니다. 컴퓨터의 다른 프로그램이 볼 수 있기 때문입니다.
- 데이터는 `~/.jeo-bot`에 있습니다. `JEO_BOT_HOME`으로 다른 폴더를 정할 수 있습니다.

## 터미널에서 처음 시작하기

```bash
jbs login                                    # AI 연결하기: 목록에서 고릅니다
jbs team templates install --all --korean    # 기본 봇 8개를 한국어 이름으로 추가, 제오가 대표 봇
jbs team enable                              # 팀 켜기
jbs                                          # 제오에게 말 걸기
```

봇이 하나만 필요하면 팀에 관한 두 줄 대신 `jbs setup`을 씁니다. 준비된 AI를 찾고, 몇 가지를 물은 뒤 `secretary` 봇을 만듭니다. 아래 예시에서는 이 봇을 쓰지만 다른 봇도 됩니다.

| 명령어 | 하는 일 |
|---|---|
| `jbs setup` | AI 순서, 생각하는 시간, 봇, 그리고 원하면 채널을 묻습니다. `Enter`를 누르면 추천 값을 씁니다 |
| `jbs setup --yes --default-bot secretary` | 질문 없이 같은 설정을 합니다 |
| `jbs setup --dry-run` | 찾은 것만 보여 주고 아무것도 쓰지 않습니다 |
| `jbs init` | `~/.jeo-bot` 폴더만 만들고 다음에 할 일을 보여 줍니다 |
| `jbs doctor` | 폴더, 데이터베이스, 로그인, 키, 규칙을 점검합니다 |

`jbs setup`의 옵션: `--strategy task_auto|priority|cost|local_first`, `--providers <a,b>`, `--thinking <level>`, `--default-bot <name>`, `--workspace <dir>`, `--force`, `--dry-run`, `--yes`(`-y`, `--non-interactive`와 같음), `--skip-ollama-probe`, `--claude-config-dir <dir>`, `--json`.

- **새 봇에는 프로젝트 폴더가 필요합니다.** 그 폴더에서 `jbs setup`을 실행하거나, 물어볼 때 경로를 입력하거나, `--workspace <dir>`을 붙입니다. 홈 폴더에는 `~/.jeo-bot`이 있으므로 쓸 수 없습니다. 쓸 수 없는 폴더면 이유가 나옵니다. `--yes`를 붙였다면 아무것도 저장하지 않고 끝납니다.
- **이미 있는 `router.json`은 그대로 둡니다.** `--force`를 붙이면 새로 씁니다. `jbs login`도 이 파일을 만듭니다. 나중에 setup을 실행할 생각이면 `--no-sync`를 붙여 로그인합니다: `jbs login claude --no-sync`.
- **터미널이 없는 스크립트에서는** `--yes`나 `--dry-run`이 필요합니다.

**"no AI is connected"**: AI를 연결하기 전에는 봇이 답하지 않습니다. `jbs login`을 실행하세요. `jbs provider list`를 실행하면 준비된 AI가 나옵니다. 연결했는데 쓰이지 않는 AI가 있으면, 이를 바꾸는 명령이 오류에 나옵니다.

## 봇과 대화하기

| 명령어 | 하는 일 |
|---|---|
| `jbs` | 터미널 전체 화면입니다. 대화, 작업 목록 등을 볼 수 있습니다. 팀의 대표 봇을 열고, 없으면 `secretary`, 그것도 없으면 첫 번째 봇을 엽니다 |
| `jbs tui --bot <bot>` | 다른 봇으로 같은 화면을 엽니다 |
| `jbs chat --bot <bot>` | 한 줄씩 주고받는 대화입니다. `/help`는 명령 목록, `/new`는 새로 시작, `/quit`은 끝내기입니다 |
| `jbs ask <bot> "<text>"` | 한 번 묻고 답을 받습니다 |

```bash
jbs ask secretary "오늘의 우선순위를 요약해 줘" --dry-run
jbs ask secretary "이 Rust 오류 핸들러를 리팩터링해 줘" --profile coding
jbs ask secretary "안녕하세요" --provider openai --model gpt-4o-mini
jbs ask secretary "안녕하세요" --provider claude-cli
```

다음 옵션은 `ask`, `chat`, `tui`에서 쓸 수 있습니다.

| 옵션 | 뜻 |
|---|---|
| `--provider <name>` | 이 AI를 씁니다. 예: `claude-cli`, `openai`, `ollama`. [모든 이름](#ai-이름). `router`는 JeoBts가 고릅니다 |
| `--agent <name>` | 이 명령줄 에이전트를 씁니다: `agy`, `claude`, `codex`, `jeo`, `gemini`, `opencode`, `pi` |
| `--account <name>` | 에이전트의 이 계정을 씁니다 |
| `--model <name>` | 이 모델을 씁니다. `--provider router`와 함께 쓸 수 없습니다 |
| `--profile <name>` | 라우터가 고르는 기준입니다: `default`, `fast`, `coding`, `reasoning`, `cheap`, `local` |
| `--thinking <level>` | `auto`, `off`, `low`, `medium`, `high`, `max` |
| `--role chat\|coding` | 질문에 답하거나 파일 작업을 합니다 |
| `--workspace <dir>` | 이 대화에 쓸 폴더 |
| `--skills-dir <dir>` | 스킬이 있는 폴더 하나 더 |
| `--timeout-secs <n>` | 이만큼의 초가 지나면 더 기다리지 않습니다 |
| `--confirm-owner` | 봇이 물어볼 일을 미리 승인합니다 |
| `--dry-run` | AI 없이 시험합니다. `--mock-reply <bot>=<text>`로 예시 답을 정합니다 |
| `--claude-config-dir <dir>` | `claude`의 다른 설정 폴더 |

아래에서 **AI 옵션**이라고 하면 이 가운데 `--provider`, `--profile`, `--model`, `--timeout-secs`, `--skills-dir`, `--claude-config-dir`, `--mock-reply`를 말합니다.

`tui`와 `chat`에는 `--plain`(전체 화면 없이 한 줄씩, `--no-tui`와 같음)과 `--live`(실제 답변, 기본값)도 있습니다. 터미널이 아닌 곳에서 실행하면 `jbs`는 자동으로 한 줄씩 대화합니다.

생각하는 시간은 명령이나 대화에서 정한 값, 봇에 정한 값, `router.json`의 값 순으로 적용됩니다. 봇에 정한 값은 JeoBts나 JEV가 스스로 고르는 값의 상한이기도 합니다. 전체 화면의 단축키와 명령은 [`TUI.ko.md`](./TUI.ko.md)에서 설명합니다.

## 화면, 휴대폰, 백그라운드

| 명령어 | 하는 일 |
|---|---|
| `jbs ui` | `http://127.0.0.1:4789/`에서 화면을 시작하고 로그인 토큰을 출력합니다 |
| `jbs mobile` | 휴대폰 접속을 켜고 QR 코드를 보여 줍니다 |
| `jbs mobile status` | 켜져 있는지, 주소가 무엇인지, 어떤 기기가 쓰는지 보여 줍니다 |
| `jbs mobile off` | 휴대폰 접속을 끊습니다. JeoBts가 꺼져 있거나 응답하지 않아도 됩니다 |
| `jbs service install` | 지금 백그라운드에서 화면을 시작하고, 로그인할 때마다 다시 시작합니다 |
| `jbs service status`, `start`, `stop`, `uninstall` | 백그라운드 서비스를 관리합니다 |
| `jbs service logs [--lines <n>]` | 로그의 마지막 줄을 보여 줍니다 |

`jbs ui`는 시작할 때마다 새 토큰을 만들고, 터미널 창을 닫으면 끝납니다.

| `jbs ui`의 옵션 | 뜻 |
|---|---|
| `--port <n>`, `--host <address>` | 화면의 위치. 기본값은 127.0.0.1의 4789번 포트입니다 |
| `--bot <bot>` | 봇을 지정하지 않은 [다른 프로그램의 요청](./WEB_UI.ko.md#rest-api)을 맡을 봇 |
| `--token-file <path>`, `--token-env <VAR>` | 직접 정한 토큰을 씁니다. 나만 읽을 수 있는 파일이나 환경 변수에서 읽습니다 |
| `--public-origin https://<host>` | 직접 만든 터널의 공개 주소 |
| `--dry-run` | 시험 모드. 모든 답이 예시 문구입니다 |
| `--no-executor` | 작업을 보여 주기만 하고 실행하지 않습니다 |
| `--rate-limit <n>` | 1분에 받는 요청 수. 기본값은 120입니다 |
| `--allow-non-loopback` | `--host`로 다른 컴퓨터를 들일 때 필요합니다. 터널을 쓰는 편이 낫습니다 |

```bash
export JEO_BOT_UI_TOKEN="$(openssl rand -hex 24)"
jbs ui --bot secretary --token-env JEO_BOT_UI_TOKEN
```

`jbs mobile`을 쓰려면 이 컴퓨터와 휴대폰에 Tailscale이 있고, 같은 계정으로 로그인되어 있고, JeoBts가 실행 중이어야 합니다.

| `jbs mobile`의 옵션 | 뜻 |
|---|---|
| `--yes` | 이 컴퓨터의 이름이 보안 웹사이트의 공개 목록에 기록되는 데 동의합니다. 질문에 답할 수 없는 곳에서 필요합니다 |
| `--no-wait` | 코드만 보여 주고 휴대폰을 기다리지 않습니다 |
| `--plain` | 색을 쓰지 않습니다. 이때 배경이 밝으면 QR 코드를 못 읽는 휴대폰이 있습니다 |
| `--korean` | 한국어로 표시합니다 |
| `--json` | 스크립트용. 상태를 출력하고, `start` 뒤에는 `code`와 `url`을 더합니다. 묻지 않고 기다리지도 않습니다 |
| `--port <n>`, `--token-file <path>`, `--token-env <VAR>` | JeoBts를 찾지 못할 때 어느 것인지 알려 줍니다 |

종료 코드 0은 완료, 1은 아직 할 일이 있다는 뜻이며 무엇인지는 화면에 나옵니다. 모든 순서는 [`HOSTING.ko.md`](./HOSTING.ko.md)에 있습니다.

`jbs service`는 macOS에서는 launchd, Linux에서는 systemd 사용자 유닛, Windows에서는 예약 작업을 씁니다. `--port <n>`은 포트를 바꾸고, `--dry-run`은 무엇을 쓸지만 보여 줍니다. 서비스는 `~/.jeo-bot/daemon.token`에 있는, 바뀌지 않는 토큰을 씁니다.

## 실행 중이거나 기다리는 작업

웹 화면이나 터미널 전체 화면(`jbs`)에서 보낸 메시지는 작업이 됩니다. 팀에 맡긴 요청은 부분마다 작업이 됩니다. `jbs ask`와 `jbs chat`은 바로 답하므로 이 목록에 나오지 않습니다. 터미널과 웹 화면에는 같은 작업이 나옵니다. 한 번에 4개까지 실행합니다.

| 명령어 | 하는 일 |
|---|---|
| `jbs tasks list` | 최근 작업 50개. `--limit <n>`은 개수를 바꾸고, `--bot <bot>`과 `--state <state>`는 목록을 좁힙니다 |
| `jbs tasks show <id>` | 작업 하나의 질문, 고를 수 있는 답, 결과, 진행 단계를 보여 줍니다. `--events-limit <n>` |
| `jbs tasks submit <bot> "<text>"` | 작업을 목록에 넣습니다. `jbs`나 `jbs ui`가 열려 있는 동안 실행됩니다 |
| `jbs tasks confirm <id> <answer>` | 질문에 번호로 답합니다. 1 = 요청대로 진행, 2 = 바꾸지 않고 시험만 하기, 3 = 이 작업만 취소 |
| `jbs tasks cancel <id>` | 작업을 멈춥니다. `--reason <text>` |

팀에 맡긴 요청에서 파일을 바꾸지 않는 부분에는 답이 두 가지뿐입니다. 1 = 요청대로 진행, 2 = 이 작업만 취소. `jbs tasks show <id>`를 실행하면 그 작업에서 고를 수 있는 답과 번호가 나옵니다.

상태는 `queued`, `running`, `needs_confirm`, `done`, `failed`, `cancelled`입니다. `jbs tasks submit`에는 `--require-confirm`(시작하기 전에 묻기), `--title <text>`, `--followup <id>`(이 작업에 이어서), `--thinking <level>`, `--provider`, `--profile`, `--model`, `--skills-dir`, `--timeout-secs`, `--claude-config-dir`, `--mock-reply`, `--dry-run`도 쓸 수 있습니다.

```bash
jbs tasks submit secretary "릴리스 노트를 요약해 줘" --thinking high --require-confirm
jbs tasks list
jbs tasks confirm <id> 1    # 목록의 번호, 그다음 답
```

## 봇

| 명령어 | 하는 일 |
|---|---|
| `jbs list` | 모든 봇 |
| `jbs create <name>` | 새 봇을 만듭니다. 읽기만 할 수 있고, 현재 폴더가 프로젝트 폴더가 됩니다 |
| `jbs show <bot>` | 봇의 설정 |
| `jbs edit <bot> [options]` | 설정을 바꿉니다. `--pause`는 일시정지, `--resume`은 다시 켜기입니다 |
| `jbs rm <bot>` | 봇을 삭제합니다. 팀을 이끈 적이 있으면 그 실행과 답변도 함께 삭제되므로 먼저 묻습니다. `--yes`를 붙이면 묻지 않습니다 |

`jbs bot create`, `jbs bot list` 등도 같은 일을 합니다.

| `create`와 `edit`의 옵션 | 뜻 |
|---|---|
| `--name <name>`, `--description <text>` | 목록에 보이는 이름과 설명 |
| `--slug <short-name>` | `create`만. 정하지 않으면 이름에서 만듭니다. 이름에 로마자가 없으면 `bot`, `bot-2` 순으로 정합니다 |
| `--access <mode>` | `readonly`(읽기만), `worktree-write`(정해진 폴더의 파일을 바꿀 수 있음), `full` |
| `--workspace <dir>` | 읽을 폴더 |
| `--coding-workspace <dir>` | 파일을 바꿔도 되는 폴더 |
| `--provider`, `--agent`, `--account`, `--model`, `--thinking`, `--role` | 이 봇의 AI. 뜻은 [위](#봇과-대화하기)와 같습니다. `--orca-account <name>`은 Orca 계정입니다 |
| `--avatar <name>` | 그림: `jeo`, `nubi`, `dalkak`, `kkom`, `tok`, `jaekkak`, `memo`, `pixel` |
| `--soul-file <path>` | 텍스트 파일에 적은 성격 |
| `--template <name>` | `create`만. 준비된 성격: `secretary`, `coding-reviewer`, `release-ops`, `research-analyst`, `triage-assistant` |
| `--tools <a,b>` | `read`, `find`, `search`, `ls`, `jeox` 가운데 쓸 수 있는 도구 |
| `--skills <a,b>`, `--skills-dir <dir>` | 쓸 수 있는 스킬과 스킬이 더 있는 폴더 |
| `--allow-mcp` | 읽기만 하는 봇도 [다른 프로그램의 도구](#다른-프로그램의-도구-mcp)를 쓸 수 있게 합니다 |
| `--clear <what>` | `edit`만. 기본값으로 되돌립니다: `avatar`, `tools`, `skills`, `skills-dirs`, `provider`, `agent`, `role` |

```bash
jbs create Reviewer --workspace ~/my-project --avatar kkom
jbs edit reviewer --thinking high --description "보내기 전에 바뀐 내용을 읽어 줍니다"
```

**`--access full`은 신중하게 쓰세요.** 전체 권한이 있는 코딩 봇은 터미널에서 일을 맡기면 자기 작업 폴더의 파일을 묻지 않고 바꿉니다. 브라우저, 팀, 채널, [예약 작업](#정해진-시간에-실행)에서는 그대로 묻습니다.

봇마다 `~/.jeo-bot/bots/<bot>/` 폴더가 있습니다. `SOUL.md`는 성격, `MEMORY.md`는 늘 기억하는 내용, `skills/`는 스킬, `bot.json`은 설정입니다.

## 봇 팀

```bash
jbs team templates install --all --korean
jbs team enable
jbs team run "새 메모 앱으로 옮기는 일을 도와주세요:
1. 작은 팀에 맞는 메모 앱 세 가지 비교하기
2. 다음 주 전환 계획 세우기
3. 팀에 알리는 친근한 이메일 쓰기" --dry-run
```

`--dry-run`은 누가 어떤 부분을 맡는지 보여 줍니다.

```text
  1. 작은 팀에 맞는 메모 앱 세 가지 비교하기 - 누비 (@nubi): done
  2. 다음 주 전환 계획 세우기 - 재깍 (@jaekkak): done
  3. 팀에 알리는 친근한 이메일 쓰기 - 톡 (@tok): done
```

실제로 일을 맡길 때는 빼고 실행합니다. 그다음부터는 `jbs chat --bot jeo`처럼 제오에게 바로 말하면 됩니다.

| 명령어 | 하는 일 |
|---|---|
| `jbs team` | 팀원, 지금 할 수 있는 일, 진행 중인 실행 |
| `jbs team enable`, `disable` | 팀을 켜거나 끕니다 |
| `jbs team host <bot>` | 대표 봇을 고릅니다. `none`은 대표를 없앱니다 |
| `jbs team add <bot>...` | 봇을 추가하거나 팀에서 맡는 역할을 바꿉니다 |
| `jbs team remove <bot>...` | 팀에서 뺍니다. 봇은 남습니다 |
| `jbs team templates` | 기본 봇. `install <id>...`나 `install --all`로 추가하고, `--korean`을 붙이면 한국어 이름이 됩니다 |
| `jbs team jev off\|watch\|assist\|strict` | [JEV](./SELF_EVOLVING.ko.md)의 의견을 얼마나 따를지 정합니다 |
| `jbs team route "<text>"` | 누가 맡을지만 보여 줍니다. 실행하지 않습니다 |
| `jbs team run "<text>"` | 팀에게 맡깁니다. `--dry-run`, `--no-wait`, `--session <id>` |
| `jbs team runs [--limit <n>]` | 최근 실행 |
| `jbs team show <run>` | 실행 하나. `--full`은 답을 모두 보여 주고, `--wait`은 이어서 실행합니다 |
| `jbs team why <run> [part]` | 봇을 고른 이유 |
| `jbs team approve <run>` | 계획을 승인합니다. `--wait`을 붙이면 바로 실행합니다 |
| `jbs team resolve <run> <part> done\|retry\|stop` | 결정이 필요한 부분을 어떻게 할지 정합니다. `--wait`을 붙이면 바로 이어서 실행합니다 |
| `jbs team cancel <run>` | 실행을 멈춥니다. `--reason <text>` |
| `jbs team correct <run> <part> <bot>` | 누가 맡았어야 하는지 적어 둡니다. 보고서에 반영됩니다 |
| `jbs team report` | 지금까지 봇을 얼마나 잘 골랐는지 보여 줍니다 |
| `jbs team eval` | 예시 요청 목록으로 시험합니다. `--file <tsv>`는 직접 만든 목록을 쓰고, `--jev`는 JEV에게도 묻습니다 |

`jbs team add`의 옵션: `--title <text>`, `--skills <a,b>`, `--use-when <text>`, `--avoid-when <text>`, `--priority <0-10>`, `--max-parallel <1-3>`, `--mode <mode>`, `--allow-coding` 또는 `--no-coding`, `--on` 또는 `--off`. 뜻은 [`TEAM.ko.md`](./TEAM.ko.md)에서 설명합니다.

## AI 계정과 모델

### AI 이름

| 종류 | 이름 | 필요한 것 |
|---|---|---|
| 로그인해서 쓰는 프로그램 | `agy-cli`, `claude-cli`, `codex-cli`, `jeo-cli`, `gemini-cli`, `pi-cli`, `opencode-cli`(파일 작업만) | `jbs login <agent>` |
| 키로 쓰는 온라인 서비스 | `openai`, `anthropic`, `gemini`, `openrouter` | 키 |
| 내 컴퓨터나 내 서버의 모델 | `ollama`, `llama-cpp`, `vllm` | 실행 중인 서버 |
| `router` | 위에서 하나를 쓰고, 실패하면 다음 것을 씁니다 | `jbs setup`, `jbs login` 또는 `jbs router init` |
| `mock` | AI 없이 나오는 예시 문구 | 없음 |

로컬 서버의 주소는 `OLLAMA_HOST`(이 컴퓨터만), `LLAMA_CPP_BASE_URL`, `VLLM_BASE_URL`이나 `--base-url`로 정합니다. `llama-cpp`와 `vllm`은 공개 `https://` 주소도 받습니다.

### 로그인과 키

| 명령어 | 하는 일 |
|---|---|
| `jbs login` | 목록에서 AI를 골라 연결합니다 |
| `jbs login <name>` | 이 AI를 연결합니다: `agy`, `claude`, `codex`, `jeo`, `gemini-cli`, `opencode`, `pi`, `openai`, `anthropic`, `gemini`, `openrouter`, `ollama`, `llama-cpp`, `vllm`. `gemini`는 키, `gemini-cli`는 프로그램입니다. 프로그램에는 `jbs auth login`의 옵션을, 키에는 `jbs provider set`의 옵션을 쓸 수 있습니다 |
| `jbs logout <name>` | 로그아웃하거나 키를 지웁니다 |
| `jbs provider list` | 모든 AI와 준비 상태 |
| `jbs provider models [name]` | 쓸 수 있는 모델. `--all`은 잠긴 모델도 보여 줍니다 |
| `jbs provider test <name>` | 연결을 시험합니다. `--timeout-ms <n>` |
| `jbs provider set <name>` | 키, 모델, 주소를 정합니다: `--api-key-stdin`, `--api-key-env <VAR>`, `--local`, `--model <name>`, `--base-url <url>` |
| `jbs provider unset <name>` | 지웁니다 |
| `jbs provider select <name>` | 이 AI를 먼저 씁니다. `--model <name>`으로 모델도 정할 수 있습니다. `--bot <bot>`을 붙이면 이 봇만 바뀝니다 |

JeoBts는 각 프로그램의 명령으로 로그인 여부를 확인합니다. 다른 프로그램의 토큰이나 비공개 파일은 읽지 않습니다.

```bash
# 키: 보이지 않게 입력하거나, 환경 변수나 다른 명령에서 받습니다
jbs provider set openai --model gpt-4.1 --sync-router
jbs provider set anthropic --api-key-env ANTHROPIC_API_KEY --sync-router
printf '%s\n' "$OPENAI_KEY" | jbs provider set openai --api-key-stdin --sync-router

# 이 컴퓨터의 모델
jbs provider set ollama --model llama3.2 --base-url http://127.0.0.1:11434 --sync-router
jbs provider set llama-cpp --local --model local-model --base-url http://127.0.0.1:8080/v1 --sync-router
jbs provider set vllm --local --model default --base-url http://127.0.0.1:8000/v1 --sync-router

# 먼저 쓸 AI
jbs provider select openai --model gpt-4.1
jbs provider select agy-cli --bot secretary
```

`--sync-router`는 라우터가 쓰는 목록에 AI를 넣거나 뺍니다. `list`와 `models`에는 `--refresh`(다시 확인)와 `--skip-local-probe` 또는 `--skip-ollama-probe`(이 컴퓨터의 서버는 빼기)도 쓸 수 있습니다. `--claude-config-dir <dir>`은 `list`, `models`, `select`에서 쓸 수 있습니다.

키는 나만 읽을 수 있는 `~/.jeo-bot/credentials.json`에 저장되고 다시 표시되지 않습니다. JeoBts는 다음 순서로 키를 찾습니다.

1. 라우터 항목에 적힌 환경 변수
2. `credentials.json`
3. 기본 환경 변수: `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `GEMINI_API_KEY` 또는 `GOOGLE_API_KEY`, `OPENROUTER_API_KEY`, `LLAMA_CPP_API_KEY`, `VLLM_API_KEY`

### 에이전트와 여러 계정

`jbs auth`(`jbs agents`와 같음)는 로그인해서 쓰는 프로그램을, `jbs account`는 한 프로그램의 여러 계정을 관리합니다. 계정마다 `~/.jeo-bot/accounts/` 안에 폴더가 따로 있습니다.

| 명령어 | 하는 일 |
|---|---|
| `jbs auth status` | 로그인 상태와 Orca 계정. `--refresh`는 다시 확인합니다 |
| `jbs auth login <agent>`, `logout <agent>` | 로그인과 로그아웃. 로그인에는 `--device-auth`, `--via-orca`, `--no-sync`를 쓸 수 있습니다 |
| `jbs auth models [agent]` | 모델 목록. `--all`은 잠긴 모델도 보여 주고, `--refresh`는 다시 확인합니다 |
| `jbs auth select --agent <agent>` | `--account`, `--model`, `--role chat\|coding\|both`를 고릅니다 |
| `jbs auth sync-router` | 로그인한 에이전트를 모두 라우터에 넣습니다 |
| `jbs account add --agent <agent> --label <name>` | 계정을 추가합니다. `--select`를 붙이면 바로 씁니다. `--device-auth`, `--no-sync`. `jeo`에는 `--provider anthropic\|openai\|gemini\|antigravity\|ollama`도 있습니다 |
| `jbs account list` | 모든 계정. `--agent <agent>`, `--refresh` |
| `jbs account select --agent <agent> --account <name>` | 이 계정을 씁니다. `system`은 프로그램에 직접 로그인한 계정입니다. `--model`, `--role chat\|coding\|both` |
| `jbs account rm --agent <agent> --account <name> --confirm-owner` | 계정과 그 폴더를 삭제합니다 |

```bash
jbs account add --agent claude --label work --select
jbs ask secretary "우선순위를 요약해 줘" --agent claude --account work
```

`--claude-config-dir <dir>`은 `login`과 `logout`을 뺀 모든 `jbs auth` 명령과 `jbs account select`에서 쓸 수 있습니다.

`jbs account`로 만든 계정은 대화와 파일 작업에 바로 적용됩니다. `orca account select`로 고른 계정은 Orca가 실행하는 프로그램에만 적용됩니다.

### AI 순서

라우터는 정해진 순서대로 AI를 쓰고, 실패한 AI는 잠시 건너뜁니다. JeoBts가 특정 AI를 우선하지는 않습니다. 순서는 `~/.jeo-bot/router.json`에 있습니다.

| 명령어 | 하는 일 |
|---|---|
| `jbs router init` | 준비된 AI 모두로, 또는 `--providers <a,b>`로 목록을 만듭니다. `--strategy`, `--thinking`, `--force`, `--skip-ollama-probe`, `--claude-config-dir` |
| `jbs router show` | 목록 |
| `jbs router add --provider <name> --model <model>` | 항목을 추가합니다. `--profile`, `--priority`, `--cost free\|low\|medium\|high`, `--api-key-env`, `--base-url`, `--max-context`, `--cooldown-secs` |
| `jbs router remove --provider <name> --model <model>` | 항목을 뺍니다 |
| `jbs router test --prompt "<text>"` | 이 글을 어느 AI가 받을지 보여 줍니다. `--profile`, `--dry-run`, `--timeout-secs` |
| `jbs router status` | 지금 쓸 수 있는 AI와 실패한 AI |
| `jbs router reset-health [--provider <name>]` | 실패 기록을 지웁니다 |

고르는 방법은 [`ROUTER.ko.md`](./ROUTER.ko.md)에서 설명합니다.

## 파일 작업

```bash
jbs code "파서 단위 테스트를 추가해 줘" --dry-run          # 계획만 보기
jbs code "파서 단위 테스트를 추가해 줘" --confirm-owner    # 실제로 실행
```

에이전트는 현재 폴더나 `--workspace <dir>`에서 일합니다. `--confirm-owner`가 없으면 아무것도 바꾸지 않고, 어느 에이전트가 어디에서 일할지만 알려 줍니다. 다만 `--bot`에 [전체 권한](#봇)이 있는 봇을 적으면, 그 봇의 코딩 폴더에서는 묻지 않고 바꿉니다. `~/.ssh`처럼 비공개 파일이 있는 폴더는 거부합니다.

옵션: `--agent <agent>`, `--account <name>`, `--model <model>`, `--bot <bot>`, `--thinking <level>`, `--profile <name>`, `--timeout-secs <n>`, `--parent-task <id>`, `--claude-config-dir <dir>`, `--json`.

봇 하나에게 계속 맡기려면 역할과 폴더를 정해 줍니다.

```bash
jbs create coder --agent claude --role coding --access worktree-write --coding-workspace ~/my-project
```

## 단체 대화

단체 대화에서는 `@`로 부른 봇만 답합니다. `@nubi`처럼 짧은 이름으로도, `@누비`처럼 화면에 보이는 이름으로도 부를 수 있습니다. 봇끼리도 이렇게 서로 부릅니다. `@제오야`, `@누비한테`, `@메모님께`처럼 이름 바로 뒤에 조사나 호칭을 붙여도 됩니다. `@메모장`처럼 다른 낱말이 되면 아무도 부르지 않습니다. 이름이 같은 봇이 둘이면 그 이름으로는 아무도 부르지 않고, `jbs`가 그렇다고 알려 줍니다. 그럴 때는 봇마다 다른 짧은 이름으로 부릅니다. 터미널에서는 단체 대화를 room이라고 부릅니다.

| 명령어 | 하는 일 |
|---|---|
| `jbs room create <name> --members <a,b>` | 새 단체 대화. `--max-hops <n>`(기본값 4)은 말을 넘기는 횟수, `--max-turns <n>`(기본값 12)은 답의 수를 제한합니다 |
| `jbs room list` | 모든 단체 대화와 번호 |
| `jbs room post <id> "<text>"` | 단체 대화에 글을 씁니다. `@`로 봇을 불러야 답합니다 |
| `jbs room history <id> [--limit <n>]` | 최근 메시지 |
| `jbs room stop <id>` | 진행 중인 답을 멈춥니다. 다음에 글을 쓰면 다시 시작합니다 |

```bash
jbs room create ops --members secretary,reviewer
jbs room list
jbs room post <id> "@secretary 체크리스트 초안을 써 줘" --dry-run \
  --mock-reply "secretary=@reviewer 확인해 주세요" --mock-reply "reviewer=NO_REPLY"
```

더할 말이 없는 봇은 `NO_REPLY`라고 답하고, 단체 대화에는 아무것도 나오지 않습니다. `post`에는 `--sender <name>`, `--dry-run`, [AI 옵션](#봇과-대화하기)도 쓸 수 있습니다.

## 기억

봇의 기억은 세 단계입니다. `MEMORY.md`는 질문할 때마다 함께 전달되고, 저장한 사실은 질문마다 찾아보며, 오래된 줄은 보관 파일로 옮겨집니다.

| 명령어 | 하는 일 |
|---|---|
| `jbs memory add <bot> "<fact>"` | 사실을 저장합니다. `--tags <a,b>`, `--source <name>` |
| `jbs memory list [--bot <bot>] [--limit <n>]` | 저장한 사실과 번호 |
| `jbs memory search "<text>" [--bot <bot>] [--limit <n>]` | 찾습니다 |
| `jbs memory stats <bot>` | 얼마나 있는지 보여 줍니다 |
| `jbs memory compact <bot> [--keep <n>]` | `MEMORY.md`의 오래된 줄을 보관 파일로 옮깁니다. 기본값은 20줄 남기기입니다 |
| `jbs memory forget <id>` | 사실을 모든 곳에서 지웁니다 |

`forget`으로 지운 내용은 14일 동안 다시 저장되지 않습니다. 봇이 실수로 다시 배우지 않게 하려는 것입니다. `jbs memory add ... --force`를 쓰면 그래도 저장합니다.

## 정해진 시간에 실행

| 명령어 | 하는 일 |
|---|---|
| `jbs schedule add --bot <bot> --name <name> --prompt "<text>"` | 새 예약 작업. 아래에서 시간을 하나 고릅니다 |
| `jbs schedule list [--bot <bot>]` | 모든 예약 작업과 번호, 마지막 실행, 승인을 기다리는 작업 |
| `jbs schedule show <id> [--limit <n>]` | 예약 작업의 답 |
| `jbs schedule remove <id>` | 예약 작업을 삭제합니다 |
| `jbs schedule tick` | 지금 할 차례인 작업을 한 번 실행합니다. `--dry-run`과 [AI 옵션](#봇과-대화하기)도 쓸 수 있습니다 |

| 시간 | 뜻 |
|---|---|
| `--cron "0 0 * * 1-5"` | 분, 시, 일, 월, 요일을 **UTC**로 적습니다. 이 예는 월요일부터 금요일까지 UTC 0시, 한국 시간 오전 9시입니다 |
| `--every-ms <n>` | 이만큼의 밀리초마다 다시 실행합니다. 1000 이상이어야 하고, 한 시간은 `3600000`입니다 |
| `--once-at 2027-01-04T09:00:00+09:00` | 한 번만 실행합니다. 끝의 시간대를 꼭 적어야 합니다 |

웹 화면에서 **JeoBts가 켜져 있는 동안 예약 작업 실행**을 켜 두면 `jbs ui`와 백그라운드 서비스가 예약 작업을 스스로 실행합니다. 이 설정은 **휴대폰에서 쓰기** > **다른 연결 방법**에 있습니다. 켜지 않으면 `jbs schedule tick`을 쓸 때만 실행됩니다.

파일을 다루는 봇은 전체 권한이 있어도 예약 작업을 하기 전에 항상 묻습니다. 그 시간에 보고 있는 사람이 없을 수 있기 때문입니다. 이때 `jbs schedule tick`과 `jbs schedule list`는 어떤 작업이 기다리는지 알려 줍니다. 웹 화면에서 답하거나 `jbs tasks confirm <id> 1`로 승인하세요. 그 작업이 끝날 때까지 같은 예약 작업은 다시 시작하지 않습니다.

답은 이 컴퓨터에 남고, `jbs schedule show <id>`로 볼 수 있습니다. 다른 곳에도 올리려면 `--delivery slack`이나 `--delivery discord`를 붙이고, 연결된 채널은 `--channel <name>`으로, 웹훅은 `--webhook-env <VAR>`(`--webhook`도 같음)로 정합니다. 그 밖의 값인 `always`, `on_change`, `on_error`, `silent`를 쓰면 아무 데도 올리지 않습니다.

## Slack과 Discord

JeoBts는 환경 변수의 이름만 저장합니다. 토큰이나 웹훅 주소 자체는 저장하지 않습니다.

| 명령어 | 하는 일 |
|---|---|
| `jbs channel add <name> --kind slack\|discord --bot <bot>` | 채널을 연결합니다 |
| `jbs channel list`, `jbs channel show <name>` | 연결된 채널과 빠진 환경 변수 |
| `jbs channel test <name>` | 시험 메시지를 보냅니다. `--message <text>`, `--dry-run` |
| `jbs channel send <name> --message "<text>"` | 글을 올립니다. `--thread-ts <id>`, `--dry-run` |
| `jbs channel listen <name>` | 새 메시지에 답합니다. `--once`, `--interval-secs <n>`(5 이상), `--max-polls <n>`, `--dry-run`, [AI 옵션](#봇과-대화하기) |
| `jbs channel remove <name>` | 연결을 지웁니다 |

`jbs channel add`의 옵션: `--channel-id <id>`, `--token-env <VAR>`, `--webhook-env <VAR>`, `--signing-secret-env <VAR>`(Slack), `--public-key-env <VAR>`(Discord), `--room <id>`(단체 대화가 답함), `--allowed-channels <a,b>`, `--allowed-users <a,b>`, `--require-mention`(기본값) 또는 `--no-require-mention`.

```bash
jbs channel add ops-slack --kind slack --bot secretary \
  --webhook-env SLACK_WEBHOOK_URL --token-env SLACK_BOT_TOKEN \
  --signing-secret-env SLACK_SIGNING_SECRET --channel-id C01234567
jbs channel listen ops-slack --once
```

채널에 글을 쓰는 사람은 도구를 가진 에이전트와 대화할 수 없습니다. 봇은 `claude`, `pi`, `jeo`나 키로 쓰는 AI로 답합니다. 봇이 다른 에이전트로 고정되어 있으면 JeoBts가 메시지를 거부하고 무엇을 바꿔야 하는지 알려 줍니다. 파일 작업을 하는 봇은 작업을 목록에 넣기만 하고, 내가 승인하기 전에는 아무것도 시작하지 않습니다. 전체 설정은 [`CHANNELS.ko.md`](./CHANNELS.ko.md)에 있습니다.

## 다른 프로그램의 도구 (MCP)

MCP는 AI에게 도구를 주는 공통 방식입니다. 봇이 쓸 도구는 `~/.jeo-bot/bots/<bot>/tools.json`에 적습니다.

```json
{
  "version": 1,
  "servers": {
    "notes": {
      "transport": "stdio",
      "command": "/usr/local/bin/notes-mcp",
      "args": ["--read-only"],
      "tools_allow": ["search_notes"]
    }
  }
}
```

| 명령어 | 하는 일 |
|---|---|
| `jbs mcp list <bot>` | 봇의 서버와 쓸 수 있는지 여부 |
| `jbs mcp check <bot>` | 파일을 검사합니다 |
| `jbs mcp call <bot> <server> <tool>` | 도구 하나를 실행합니다. `--args-json '{"query": "milk"}'`로 값을 넘깁니다 |

읽기만 하는 봇은 `jbs edit <bot> --allow-mcp`를 실행한 뒤에 쓸 수 있습니다. 무언가를 바꿀 수 있는 도구라면 실행할 때 `--confirm-owner`를 붙입니다. `"transport": "http"`인 서버에는 `command` 대신 `url`을 적습니다. 비밀 값은 환경 변수 이름으로 적고, 파일에는 쓰지 않습니다.

## 다른 프로그램에서 내 AI 쓰기

`jbs serve`는 `http://127.0.0.1:7878`에서 내 AI를 OpenAI와 Anthropic API처럼 쓸 수 있게 합니다. 텍스트만 처리합니다.

```bash
jbs serve
```

다른 터미널에서:

```bash
export JEO_BOT_TOKEN="$(jbs proxy-key show)"
curl -fsS http://127.0.0.1:7878/v1/chat/completions \
  -H "Authorization: Bearer $JEO_BOT_TOKEN" \
  -H "Content-Type: application/json" \
  -d '{"model":"router:coding","messages":[{"role":"user","content":"Rust의 Result를 설명해 줘"}]}'
```

많은 프로그램이 주소와 키를 다음 환경 변수에서 읽습니다.

```bash
export OPENAI_BASE_URL=http://127.0.0.1:7878/v1
export OPENAI_API_KEY="$JEO_BOT_TOKEN"
export ANTHROPIC_BASE_URL=http://127.0.0.1:7878
export ANTHROPIC_API_KEY="$JEO_BOT_TOKEN"
```

그 프로그램을 실행하는 터미널에서만 설정하세요. JeoBts도 같은 변수를 읽으므로, 이 주소가 있으면 JeoBts가 OpenAI나 Anthropic을 직접 쓰지 못합니다.

| 명령어 | 하는 일 |
|---|---|
| `jbs serve` | 서버를 시작합니다. `--host`, `--port <n>`, `--rate-limit <n>`(기본값 60), `--public-origin`, `--allow-non-loopback`. `--token`은 `~/.jeo-bot/daemon.token`의 토큰을 대신하지만, 컴퓨터의 다른 프로그램이 볼 수 있으니 쓰지 않는 편이 낫습니다 |
| `jbs serve --ui` | 같은 포트에 화면도 엽니다. 작업을 보여 주기만 하고 실행하지는 않으므로, 화면은 `jbs ui`로 쓰세요 |
| `jbs proxy-key` | 다른 프로그램에 줄 키를 보여 줍니다 |
| `jbs proxy-key rotate` | 새 키를 만듭니다. 이전 키는 더 이상 작동하지 않습니다 |

다른 프로그램에는 이 키를 주고, 로그인 토큰은 주지 마세요. 이 키로는 모델만 쓸 수 있지만, 키를 가진 프로그램은 설정해 둔 모든 AI와 봇을 쓸 수 있습니다. `codex` 같은 에이전트는 답하는 동안 이 컴퓨터의 파일을 읽을 수 있으므로, 믿는 프로그램에만 주세요.

OpenAI와 Anthropic 라이브러리 설정, 더 많은 예시, 모든 제한은 [`ROUTER.ko.md`](./ROUTER.ko.md)에 있습니다.

## 스킬, 배운 내용, JEV, 화면 조작

스킬은 봇이 계속 쓸 수 있는 작업 방법입니다. `SKILL.md` 파일이나 더 짧은 `SKILL.toon` 파일(최대 1,536바이트, 있으면 먼저 씀)에 있습니다. JeoBts는 질문마다 어울리는 스킬을 많아야 3개, 합쳐서 6,144자까지 고릅니다. 가벼운 인사에는 고르지 않습니다.

| 명령어 | 하는 일 |
|---|---|
| `jbs evolve status [--bot <bot>]` | 아래 내용을 한눈에 보여 줍니다 |
| `jbs evolve skill list [--bot <bot>]` | 스킬과 그 상태 |
| `jbs evolve skill approve <bot> <skill> --confirm-owner` | 봇이 스킬을 쓰게 합니다 |
| `jbs evolve skill quarantine <bot> <skill> [--reason <text>]` | 따로 빼 둡니다 |
| `jbs evolve skill restore <bot> --batch <id>` | 빼 둔 것을 되돌립니다 |
| `jbs evolve skill retire <bot> <skill> --confirm-owner` | 완전히 없앱니다. 빼 둔 지 14일이 지나야 합니다 |
| `jbs evolve kg stats [--bot <bot>]` | 배운 내용이 얼마나 있는지 보여 줍니다 |
| `jbs evolve kg search <bot> "<text>" [--budget <n>]` | 찾습니다 |
| `jbs evolve kg ontology <bot>` | 내용의 종류와 그 관계 |
| `jbs evolve kg rollback <bot> --version <n>` | 이전 버전으로 되돌립니다 |
| `jbs evolve kg export-turtle <bot>` | Turtle 형식으로 출력합니다 |
| `jbs evolve jev status [--probe]` | JEV가 켜져 있는지, 연결되는지 보여 줍니다 |
| `jbs evolve jev shadow-report` | JEV와 규칙의 판단이 얼마나 같았는지 보여 줍니다 |
| `jbs evolve code index <bot>`, `search <bot> "<text>" [--limit <n>]` | 봇의 폴더에 있는 코드를 찾습니다 |
| `jbs evolve cua-status [--bot <bot>] [--limit <n>]` | 화면 조작이 켜져 있는지, 무엇을 거부했는지 보여 줍니다 |
| `jbs evolve cua-eval <bot> --action <action>` | 화면 조작 규칙을 동작 하나에 시험합니다. 실제로는 아무것도 하지 않습니다 |

`cua-eval`에서는 `--url`, `--app`, `--bundle-id`, `--text`, `--chord`, `--page-origin`, `--form-action-origin`, `--target-fingerprint`, `--session`, `--password-input`, `--oauth-flow`, `--payment-flow`, `--secure-input`, `--probe-failed`, `--confirm-owner`로 동작을 설명하거나, `--input-json <json>`으로 한꺼번에 넘깁니다.

화면 조작은 처음에 꺼져 있고(`~/.jeo-bot/jev.json`의 `cua.enabled`), 이 버전에는 마우스나 키보드를 움직이는 드라이버가 없습니다. 규칙만 있습니다. 모두 [`SELF_EVOLVING.ko.md`](./SELF_EVOLVING.ko.md)에서 설명합니다.

## 점검과 가져오기

| 명령어 | 하는 일 |
|---|---|
| `jbs --version` | 버전 |
| `jbs doctor [--json]` | 설치를 점검합니다. `--claude-config-dir <dir>` |
| `jbs policy verify [--json]` | JeoBts의 규칙을 시험 사례로 검사합니다. Rattle 컴파일러는 실행하지 않으며 결과에도 그렇게 나옵니다(`Rattle compiler executed: false`) |
| `jbs orch status`, `jbs orch backends` | 백그라운드 작업을 시작하는 방법. `tmux`가 있으면 쓰고, 없으면 없이 시작합니다. `status --backend auto\|tmux\|headless` |
| `jbs import --source <dir>` | `SOUL.md`, `MEMORY.md`, `bot.json`이 있는 폴더에서 봇을 가져옵니다. 비밀 값은 가져오지 않습니다. `--source`가 없으면 `~/.jeo/bots`에서 찾습니다. `--dry-run`은 찾은 것만 보여 줍니다 |

## 설치, 업데이트, 삭제

설치 방법은 [README](../README.ko.md#설치)에 있습니다.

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

주소는 [릴리스 페이지](https://github.com/akillness/jeo-bot/releases)에 있습니다. 백그라운드 서비스를 쓴다면 삭제하기 전에 `jbs service uninstall`을, 업데이트한 뒤에는 `jbs service install`을 다시 실행합니다.

어떤 방법으로 삭제해도 봇, 설정, 기억이 들어 있는 `~/.jeo-bot`과 기본 봇의 프로젝트 폴더인 `~/.jeo-bot-workspaces`는 남습니다. Bun이나 npm으로 설치했다면 버전마다 내려받은 프로그램도 `~/.jeo-bot/bin/<버전>/`에 남습니다. 이전 버전 폴더는 지워도 됩니다.

### 실행되는 프로그램

설치 프로그램과 스크립트는 프로그램 자체를 설치합니다. Bun이나 npm으로 설치한 `jbs`는 작은 실행기이며, 아래에서 먼저 해당하는 것을 실행합니다.

1. `JEO_BOT_BIN`을 설정했다면 그 파일만 사용합니다.
2. `~/.jeo-bot/bin/<버전>/`에 있는 같은 버전의 프로그램을 사용합니다. 없으면 GitHub 릴리스에서 내려받고, 크기와 SHA-256이 맞을 때만 설치합니다.

`JEO_BOT_NO_DOWNLOAD=1`을 설정했거나 소스 체크아웃에서 실행하면 아무것도 내려받지 않습니다. 이때 2번 프로그램이 없으면 직접 설치하거나 빌드한 프로그램을 `$JEO_BOT_HOME/bin/`, `dist/`, `~/.jeo-bot/bin/`, `target/release/`, `target/debug/`에서 찾습니다. 그래도 없으면 해결 방법을 보여 주고 멈춥니다. 실행기의 모든 환경 변수는 [`NPM_RELEASE.md`](./NPM_RELEASE.md#how-the-npm-launcher-finds-the-binary)(영문)에 있습니다.
