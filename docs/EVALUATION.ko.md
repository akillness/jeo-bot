# 평가 및 벤치마크 리포트

[English](./EVALUATION.md) · [한국어](./EVALUATION.ko.md)

이 문서는 `jeo-bot`의 실동작 검증 결과, 토큰 최적화 측정치, 멀티 프로세스 SQLite 동시성 벤치마크, 그리고 독립 Claude 교차 리뷰 지적사항 조치 현황을 기록합니다.

- **Round 1 실동작 평가 대상**: 커밋 `f7766c5` (`claude-opus-5-6`, 로컬 `claude-cli` + `CLAUDE_CONFIG_DIR`) — **FAIL**
- **Pass 1 수정 대상**: 커밋 `e972c6c` (`H1`, `H2`, `M2`–`M6`, `L1`–`L9` 조치) 및 커밋 `652910d` (독립 실행 런타임 분리)
- **Round 2 독립 재검증**: 커밋 `ca29437` — **FAIL** (**Critical 0 / High 0 / Medium 3 / Low 13**; Round 1 코드 지적 전체 수정 확인; Pass 2 Discord/Slack 보안 통과)
- **Pass 2b 수정 대상**: 커밋 `8e5f2b9`, `1f5c7db`, `65ec8bb` (`R2-M1`..`R2-M3` 및 `R2-L1`..`R2-L13` 조치 완료)
- **Round 3 독립 검증**: 커밋 `65ec8bb` — **PASS (공개 노출 조건부)** (**Critical 0 / High 0 / Medium 2 / Low 6**; `M1` 릴리스 드리프트는 별도 관리)
- **Pass 2c 강화 대상**: 현재 `main` (`R3-M1`, `R3-M2`, 워커 패닉 가드, `R3-L1`, `R3-L2`, `R3-L4`, `R3-L5`, `R3-L6` 조치 완료; `R3-L3` 정직 문서화)
- **릴리스 대상 (`v0.2.0`)**: `main`을 `0.2.0`으로 범프(`release/v0.2.0` + 태그 `v0.2.0`), `M1` 릴리스 드리프트 종결.
- **릴리스 대상 (`v0.3.0`)**: `main`을 `0.3.0`으로 범프(`release/v0.3.0` + 태그 `v0.3.0`), 스마트 라우터·호환 프록시와 `R1`/`R2`/`L13` 하드닝 반영 (`58` Rattle 정적 패리티 체크, `rattleCompilerExecuted: false`).
- **릴리스 브랜치 대상 (`v0.4.0`)**: `main`을 `0.4.0`으로 범프하고 `release/v0.4.0`을 분기(`v0.4.0` GitHub Release / npm 배포는 미실행, npm은 `0.3.0` 유지); Stage 1 TUI/`task_fsm`, 자가진화 Phase A–C(`jeo-bot-jev`, `jeo-bot-kg` / `kg.db` v1, `state.db` v5, 옵트인 CUA), Stage 2 + Orca 3-영역 웹 UI, 멀티 프로바이더·멀티 계정 에이전트 로그인·모델 라우터 반영 (`6`개 Rattle 명세 크레이트, `140`개 상수/시그니처 + `36`개 `task_fsm` 전이 정적 패리티, `rattleCompilerExecuted: false`).

---

## 표 1 — 실동작 E2E 검증 (Claude `claude-opus-5-6`)

커밋 `f7766c5` 릴리스 바이너리와 로컬 인증된 Claude Code CLI(`CLAUDE_CONFIG_DIR` 전달; 계정 이메일은 boolean 여부만 확인하고 어디에도 기록하지 않음)로 측정했습니다.

| 점검 항목 | 명령 / 범위 | 결과 | 핵심 근거 |
|---|---|---|---|
| 환경 진단 | `jeo-bot doctor --json` | PASS | `claude_cli_available: true`, `claude_cli_logged_in: true`, `authMethod: claude.ai`, `policy_all_passed: true` |
| 단건 실질의 | `ask --provider claude-cli --json` | PASS | `dry_run: false`, 모델 `claude-opus-5-6`, **2.2초**, 응답에 `5` 포함 |
| 2-봇 룸 실연동 | `room post` (`@mention` 핸드오프) | PASS | **10.9초**, 봇 응답 3건, 핸드오프 4건 (3 `done`, 1 `quiet`), 최대 hop 2 |
| 3계층 메모리 | `memory compact --keep 1` + `memory stats` | PASS | Core 1줄 유지, 2줄 아카이브, Recall FTS5 3건, `archive.md` 2줄 |
| 룸 제어 | `room history` + `room stop` | PASS | 시퀀스 4까지 펜스 중단 확인 |
| 정책 미러 | `jeo-bot policy verify --json` | PASS | **5/5** 통과 (`rattle_compiler_executed: false`) |
| 환경 변수 격리 | `claude-cli` 자식 환경 화이트리스트 | PASS | 외부 하네스·미등록 호스트 키 제거, `CLAUDE_CONFIG_DIR`만 전달 |
| 프롬프트 인젝션 | XML 펜스 및 데이터 전용 메모리 태그 | PASS | 닫힘 태그 이스케이프 적용, 메모리는 데이터 전용으로 표기 |
| 타임아웃 가드 | `ask --provider claude-cli --timeout-secs 1` | PASS | **1.04초** 내 종료 |
| 개인정보 스캔 | 저장소 전체 이메일/로컬 경로 grep | PASS | **0건** |

---

## 표 1b — Round 3 실동작 E2E 검증 (Claude `claude-opus-5-6`, 커밋 `65ec8bb`)

| 점검 항목 | 명령 / 범위 | 결과 | 핵심 근거 |
|---|---|---|---|
| 환경 진단 | `jeo-bot doctor --json` | PASS | `claude_cli_logged_in: true`, `rattle_compiler_executed: false`, 외부 오케스트레이터 필드 0건 |
| 단건 실질의 | `ask --provider claude-cli --json` | PASS | `dry_run: false`, 모델 `claude-opus-5-6`, **2.62초**, 정답 확인 |
| 프롬프트 예산 | `PromptBudgetStats` (합성 스킬) | PASS | `3,829 → 88` 토큰 (**3,741 절감 / 97%**), `toon_skills_used: 1` |
| 2-봇 룸 실연동 | `room post` (`@mention` 핸드오프) | PASS | **8.99초**, 봇 응답 2건, 핸드오프 3건 (2 `done`, 1 `quiet`), 최대 hop 2, `room stop` exit 0 |
| 동시 Slack 실인그레스 | 서명된 이벤트 `3`건 동시 전송 | PASS | **15–19 ms** 내 ACK, **6.8초** 이내 `3/3` 정상 응답 |
| 패리티/패키지/스캔 | `check-rattle-parity`, `check-package`, 개인정보·외부 오케스트레이터 | PASS | `48` 체크 (`rattleCompilerExecuted: false`), `73` 파일, 개인정보 **0건**, 외부 오케스트레이터 **0건** |

---

## 표 2 — 토큰 최적화 및 프롬프트 예산

| 시나리오 | 전체 기준선 (토큰) | 주입량 (토큰) | 절감량 (토큰) | 절감률 (%) | 라우팅 / 포맷 상세 |
|---|---|---|---|---|---|
| Claude 실질의 `ask` (스킬 `1`건 매칭) | 3,911 | 147 | **3,764** | **96%** | `toon_skills_used: 1` (`SKILL.toon` 120 B vs `SKILL.md` 15,156 B) |
| 다중 스킬 라우팅 (외부 스킬 `4`개) | 4,942 | 121 | **4,821** | **97%** | 어휘 점수 Top-K 라우팅으로 매칭된 Tier-1 `SKILL.toon`만 주입 |
| 기권 게이트 (`hello thanks ok in to`) | 4,906 | 49 | **4,857** | **99%** | 일상 대화에서 스킬 `0`개 주입 |

> **측정 방법론 주석 (`L8`)**: 토큰 절감량은 CJK 가중 단조 휴리스틱(`ASCII=1`, `비-ASCII=2`, 합산 후 `/4` 올림)으로 산출하며, 전체 `SKILL.md` 카탈로그·전체 Core 메모리·생략된 룸 히스토리를 모두 주입하는 기준선 대비 비교값입니다. Pass 1(`e972c6c`)부터 `room_messages_omitted`는 64건 슬라이스 상한 대신 SQL `COUNT(*)`로 정확한 생략 수를 계산합니다.

---

## 표 3 — 멀티 프로세스 SQLite 동시성 벤치마크 (H2 수정 전후 비교)

격리된 임시 `JEO_BOT_HOME` 내 단일 `state.db`에 대해 병렬 `jeo-bot room post ... --dry-run --json` OS 프로세스를 동시 실행해 측정했습니다.

| 워크로드 | 총 요청 수 | Round 1 (`f7766c5`, 지연 `SAVEPOINT`) 실패 | Pass 1 (`652910d`, `BEGIN IMMEDIATE` + WAL + `busy_timeout=10000`) 실패 | `locked` 오류 (Pass 1) | 소요 시간 (Pass 1) | `running` 고착 (수정 후) |
|---|---|---|---|---|---|---|
| `2` 병렬 × `10`라운드 (개별 룸) | 20 | 10 / 20 (50%) | **0 / 20 (0%)** | 0 | 0.08초 | 0 |
| `3` 병렬 × `10`라운드 (개별 룸) | 30 | 16 / 30 (53%) | **0 / 30 (0%)** | 0 | 0.10초 | 0 |
| `5` 병렬 × `10`라운드 (개별 룸) | 50 | 30 / 50 (60%) | **0 / 50 (0%)** | 0 | 0.14초 | 0 |
| `10` 병렬 × `10`라운드 (개별 룸) | 100 | 64 / 100 (64%) | **0 / 100 (0%)** | 0 | 0.22초 | 0 |
| `40` 병렬 (동일 룸) | 40 | 24 / 40 (60%) + **`running` 1건 고착** | **0 / 40 (0%)** | 0 | 0.09초 | **0** (전체 `240/240` `done`) |
| `40` 병렬 × `5`라운드 (동일 룸, Round 2 `ca29437`) | 200 | — | **0 / 200 (0%)** | 0 | 0.76초 | **0** |
| `40` 병렬 × `5`라운드 (개별 룸, Round 2 `ca29437`) | 200 | — | **0 / 200 (0%)** | 0 | 0.47초 | **0** |
| `10×10` 개별 / `40` 동일 / `40×5` 동일 (Round 3 `65ec8bb` 재측정) | 100 / 40 / 200 | — | **0/100, 0/40, 0/200 (0%)** | 0 | — | **0** |

### 표 3b — 인그레스 버스트 및 거부 복원력 (Round 3 `65ec8bb`)

| 검증 항목 | 결과 | 근거 |
|---|---|---|
| 워커 풀 `84`건 동시 버스트 | PASS | `72`건 수락 (`8` 실행 + `64` 대기) + `12`건 `503`, 최장 응답 **151 ms**, **`12/12`** 재시도 성공 |
| `413` 수신 (`256 KiB + 1 B` 및 `1 MiB`) | PASS | Slack/Discord 양쪽 **`10/10`** 정상 수신 (`3 MiB`는 `512 KiB` 드레인 상한 초과로 `0/10`, 요청 자체는 차단) |
| 레이트 리미트 격리 (`80`건 미인증 → 서명 요청) | PASS | 미인증 `60` `401` + `20` `429` 이후 서명된 Slack/Discord 요청 **`200`** 통과 |
| 느린 청크 `501` `32`연결 | Pass 2c 수정 (`R3-M1`) | Round 3에서 `/healthz` `503` 기아 재현; Pass 2c에서 드레인 전 슬롯 선반환 + `1초` 전체 드레인 데드라인 적용 |
| 단일 룸 `8`건 버스트 (6초 턴) | Pass 2c 수정 (`R3-M2`) | Round 3에서 `200` ACK 후 `3/8` 유실; Pass 2c에서 룸별 FIFO 큐 + 살균 실패 안내 추가 |

> **Round 2 Claude 실연동 (`ca29437`, `claude-opus-5-6`)**: `ask` **2.68초**(`dry_run: false`, `2 + 3 = 5` 정답 확인); `PromptBudgetStats` `3829 → 88` 토큰(**3741 절감, 97%**, `toon_skills_used: 1`, 합성 스킬); 2-봇 `room post` **7.77초**(응답 2건, 핸드오프 3건: 2 `done`, 1 `quiet`, 최대 hop 2); 병렬 `init` 20회 호출 5/5 성공; 외부 오케스트레이터 및 추적 파일 개인정보 grep **0건**.

`e972c6c`에서 해결한 근본 원인: 기존 `StateDb::with_savepoint`는 `conn.is_autocommit()` 상태에서 지연(deferred) `SAVEPOINT`를 시작해 읽기→쓰기 락 승격 시 `busy_timeout`을 무시하고 즉시 `SQLITE_BUSY`로 실패했습니다. 이제 최외곽 쓰기 트랜잭션은 `BEGIN IMMEDIATE`를 사용(중첩 시에만 `SAVEPOINT`), `busy_timeout = 10000`을 `journal_mode = WAL`보다 먼저 적용하며, 프로세스 간 룸 리스 경합은 지터 백오프로 직렬화하고 오류 경로에서 `fail_handoff`를 호출해 `running` 고착을 방지합니다.

---

## 표 4 — 독립 Claude 교차 리뷰 지적사항 추적표

| ID | 심각도 | Round 1 지적 내용 (`f7766c5`) | Pass 1 수정 내용 및 회귀 테스트 | Round 2 상태 |
|---|---|---|---|---|
| **H1** | High | `memory forget` 이후에도 Core 사실이 `MEMORY.md`/`memory/archive.md`에 남아 프롬프트에 계속 주입됨 | `memory:{slug}` 리스 아래 `remove_memory_lines_matching`으로 두 파일에 대한 **파일별 원자적 임시파일+rename 쓰기 2회**를 수행하며 프롬프트 조립 시에도 활성 툼스톤 필터 적용 (`e972c6c`; `memory_forget_removes_core_and_archive_and_remove_bot_purges_db`) | **Fixed** (Pass 2b에서 SHA-256 해시 + `secure_delete` 강화) |
| **H2** | High | 동시 프로세스에서 `database is locked` 다발 및 `running` 핸드오프 1건 고착 | 최외곽 `BEGIN IMMEDIATE`, `busy_timeout=10000`, `synchronous=NORMAL`, 마이그레이션 재검사, 프로세스 간 리스 백오프, 오류 경로 `fail_handoff` 가드 (`e972c6c`; `tests/concurrency.rs`, 표 3) | **Fixed** (`40×5` = `0/200`; 스레드 `serve` 경로는 `R2-M1`) |
| **M1** | Medium | 배포된 `v0.1.0` 태그(`43bf048`)가 현재 `main`보다 구버전 | `v0.2.0`에서 해결 (`main`을 `0.2.0`으로 범프, `release/v0.2.0` + 태그 `v0.2.0` 생성, 4-OS GitHub Release 바이너리 첨부, npm `jeo-bot@0.2.0` 라이브 배포) | **Closed in `v0.2.0`** (`v0.2.0`에서 종결) |
| **M2** | Medium | `remove_bot` 후 같은 슬러그 재생성 시 SQLite 메모리/FTS/스케줄 잔존 | `StateDb::purge_bot_data`로 메모리·FTS·스케줄·실행 이력·룸 멤버십·리스 삭제 및 대기/실행 핸드오프 `dead_mail` 전환 (`e972c6c`; `memory_forget_removes_core_and_archive_and_remove_bot_purges_db`) | **Fixed** |
| **M3** | Medium | 마스킹기가 따옴표 PEM 및 `ENCRYPTION_KEY=`를 놓치고 `core_memory_budget_chars`, `task-management-overview`, `disk-utilization-reports`를 오탐 | 줄 내 임의 위치 PEM 매칭(따옴표·단일 줄 지원), `ENCRYPTION_KEY=` 및 일반 `*_KEY`/`*_SECRET`/`*_TOKEN` 할당 탐지, 접두어 매칭 전 단어 경계 검사 적용 (`e972c6c`; `redact_secrets_handles_quoted_pem_encryption_key_and_word_boundaries`) | **Fixed** |
| **M4** | Medium | 시스템 프롬프트 argv 노출 및 `<group-room>` 문자 수 상한 부재 (13 × 90 KB 위험) | `--system-prompt-file`과 `0600` RAII 임시 파일로 전환(크기 제한 폴백 포함), `<group-room>`을 메시지 `16`개 및 `DEFAULT_ROOM_WINDOW_MAX_CHARS = 16384`(단일 메시지 4,096자 상한)로 제한 (`e972c6c`; `claude_cli_uses_private_0600_prompt_file_and_cleans_up`, `room_char_budget_and_turn_forgery_fence`) | **Fixed** (중단 시 임시 파일 정리는 `R2-L1`) |
| **M5** | Medium | 중첩 `schedule_tick`에서 `--once-at` 규칙 이중 실행 가능 | `claim_schedule_rule_for_tick`으로 `BEGIN IMMEDIATE` 아래 원자 클레임 및 `enabled` 재확인, DB 커밋 완료까지 리스 유지 (`e972c6c`; `overlapping_schedule_tick_fires_once_rules_only_once`) | **Fixed** (8회 중첩 실행 각 1회만 수행) |
| **M6** | Medium | 실행 중 `room stop` 호출 시 `room post`가 exit 1로 종료 | `append_bot_reply_and_reserve_followups`가 지연 응답 없이 `CancelledByStop`을 정상 반환하고 CLI는 exit 0 + 구조화 JSON 출력 (`e972c6c`; `wal_savepoint_rollback_and_fts5_memory`) | **Fixed** (실중단 3/3) |
| **L1** | Low | `--dryrun` 같은 오타 플래그 무시, `create`에 `--name <display>` 부재 | 명령별 `validate_flags`로 미지원 플래그를 즉시 비정상 종료 거부, `create <slug\|name> --name <display>` 지원 (`e972c6c`; `tests/concurrency.rs`, `test/npm-cli.test.mjs`) | **Fixed** |
| **L2** | Low | `\n[#999 human]: ...` 개행 기반 턴 위조 가능 | 각 메시지를 `<room-message seq="..." sender="...">`로 감싸고 `room-message`를 `escape_prompt_fence`에 추가 (`e972c6c`; `room_char_budget_and_turn_forgery_fence`) | **Fixed** |
| **L3** | Low | 손상된 `.forgotten.json`을 빈 값으로 무시(fail-open) | `is_recently_forgotten`이 `Result<bool, StoreError>`를 반환하도록 변경해 손상/심볼릭 링크 시 fail-closed (`e972c6c`; `wal_savepoint_rollback_and_fts5_memory`) | **Fixed** |
| **L4** | Low | 타임아웃이 직접 자식 프로세스만 종료 | `#![forbid(unsafe_code)]` 유지를 위해 `killpg` 미사용 및 500 ms 파이프 드레인 상한을 `crates/jeo-bot-ai/src/lib.rs`와 `docs/ARCHITECTURE.md`에 정직히 문서화 | 문서화 완료 (재테스트 제외) |
| **L5** | Low | 잘못된 경로·심볼릭 링크 `--skills-dir` 무음 스킵 | stderr 경고 출력(`--json` stdout은 깨끗하게 유지) (`e972c6c`) | **Fixed** |
| **L6** | Low | 한국어 조사 때문에 FTS5 Recall 미매칭 (`출시일을` vs `출시일`) | `jeo-bot-store`에서 `strip_ko_particle`을 공용 export해 Recall FTS5와 스킬 라우팅이 공유 (`e972c6c`; `wal_savepoint_rollback_and_fts5_memory`) | **Fixed** |
| **L7** | Low | `<bot-skills>`가 정적 `<bot-memory tier="core">` 앞에 배치됨 | 정적→동적 순서(persona → core → skills → recall → group-room)로 재배치 (`e972c6c`; `memory_tiers_dedup_tombstone_room_window_and_cache_order`) | **Fixed** |
| **L8** | Low | `room_messages_omitted`가 64건 조회 슬라이스에 의해 잘림 | SQL `count_room_messages`로 정확한 생략 수 계산 및 절감률 산출 기준 명시 (`e972c6c`; `memory_tiers_dedup_tombstone_room_window_and_cache_order`) | **Fixed** |
| **L9** | Low | 구버전 Claude 폴백에 `--setting-sources ""` 누락 | 폴백 시 `--disable-slash-commands --strict-mcp-config --setting-sources ""` 전달(미지원 시 자동 제외) (`e972c6c`; `claude_cli_falls_back_when_safe_mode_unknown`) | **Fixed** |

---

## 표 5 — Round 2 지적사항 및 Round 3 검증 결과 (`65ec8bb`)

| ID | 심각도 | Round 2 지적 내용 (`ca29437`) | Pass 2b 조치 내용 | Round 3 결과 (`65ec8bb`) |
|---|---|---|---|---|
| **R2-M1** | Medium (차단) | `serve`의 룸 바인딩 동시 메시지가 `bot_busy_lease_held`로 누락·중복 잠금됨 | 스레드별 `in_proc_leases`, 지터 백오프, `DeadMail` 전파, 실패 선점 해제 | **Fixed** (`4+4` = `8/8` 성공; 대규모 버스트는 `R3-M2`로 수정) |
| **R2-M2** | Medium (차단) | Discord `type: 2` 3초 초과 및 Slack 동기 실행 지연 | 제한 워커 풀(`8`/`64`); Discord `type: 5` + `PATCH`/`POST`/`DELETE`; Slack `accepted: true` + 비동기 `chat.postMessage` | **Fixed** (`type: 5` 5–20 ms, Slack 6–8 ms, 잘못된 필드 `6/6` `400`) |
| **R2-M3** | Medium | 공유 레이트 리미트 버킷 및 전체 요청 읽기 데드라인 부재 | `unauth`/`verified` 버킷 분리, `DeadlineReader` `10초` 데드라인 (`408`) | **Partly fixed** (우회는 `R3-M1`로 수정) |
| **R2-L1** | Low | `ask` 강제 종료 시 `$JEO_BOT_HOME/tmp`에 `0600` 프롬프트 파일 잔존 | PID 태깅 + 죽은 PID / 1시간 초과 스테일 정리 | **Partly fixed** (`JEO_BOT_HOME` 미설정은 `R3-L1`로 수정) |
| **R2-L2** | Low | Discord·Slack 웹훅 URL 미마스킹 | `has_webhook_secret_url` | **Fixed** (변형 URL은 `R3-L2`로 수정) |
| **R2-L3** | Low | Slack `<!subteam^...>` 멘션 미무력화 | `<!subteam^...>` 및 `<!group>` 이스케이프 | **Fixed** |
| **R2-L4** | Low | Discord가 `NO_REPLY`를 문자열 그대로 반환 | 무음/빈 응답 시 `DELETE .../messages/@original` | **Fixed** (flush 순서는 `R3-L4`로 강화) |
| **R2-L5** | Low | `--channel-id` 단독 설정 시 첫 채널 설정으로 폴백 | `select_verified_channel` fail-closed | **Fixed** |
| **R2-L6** | Low | Slack `app_mention` + `message` 동시 구독 시 중복 실행 | `event_id` + `slack_msg:{channel}:{ts}` 이중 키 중복 제거 | **Fixed** |
| **R2-L7** | Low | 미설정 프로바이더 라이브 인그레스가 `[dry-run:np]` 응답 반환 | `validate_channel_live_provider` + `fail_on_unconfigured_provider` (`503`) | **Fixed** |
| **R2-L8** | Low | `413` 응답 시 본문 미드레인으로 TCP RST 발생 가능 | `413`/`501` 드레인 + `shutdown(Shutdown::Write)` | **Fixed** (`256 KiB+1`, `1 MiB` `10/10`) |
| **R2-L9** | Low | 환경 변수 이름 검증 오류 시 영숫자 시크릿 값 그대로 출력 | `ChannelPolicyError::InvalidEnvVarName`에서 `value` 제거 | **Fixed** |
| **R2-L10** | Low | `schedule add --delivery discord\|slack` 대상 미지정 허용 | 저장소·오케스트레이터 양쪽 거부 | **Fixed** |
| **R2-L11** | Low | 삭제된 사실 평문이 `.forgotten.json` 및 `state.db` 원시 바이트에 잔존 | SHA-256 툼스톤 + `PRAGMA secure_delete = ON` + FTS5 `optimize` + WAL truncate | **Fixed** |
| **R2-L12** | Low | `channel listen` 첫 폴링 과거 응답, 일시 오류 종료, `--dry-run` 상태 변이 | 커서 시드, 재시도 루프, 읽기 전용 `--dry-run` | **Fixed** (빈 채널·실패 재시도는 `R3-L5`로 수정) |
| **R2-L13** | Low | README 다이어그램 `SAVEPOINT` 표기, `EVALUATION.md` 원자성 과장 표기 | 다이어그램 및 `H1` 표현 수정 (EN + KO) | **Fixed** (`CHANNELS.md` 표현은 `R3-L6`으로 수정) |

---

## 표 6 — Round 3 조건부 지적사항 및 Pass 2c 종결 추적표

| ID | 심각도 | Round 3 지적 내용 (`65ec8bb`) | Pass 2c 조치 내용 및 회귀 테스트 | 상태 |
|---|---|---|---|---|
| **R3-M1** | Medium (공개 노출) | `413`/`501` 드레인에 전체 데드라인이 없고 `MAX_CONNS` 슬롯을 점유해 느린 청크 `501` 32연결이 `/healthz`를 `503`으로 막음 | `write_http_json_reject_and_drain`에서 드레인 **전에** `ActiveConnGuard` 슬롯 반환 + 엄격한 **`1초` 전체 드레인 데드라인**(`512 KiB`, 읽기당 잔여시간/`100 ms`) (`slow_chunked_501_connections_release_slot_and_drain_deadline_never_starves_healthz`) | **Pass 2c 수정 완료** |
| **R3-M2** | Medium | 단일 룸 8건 버스트 시 `200` ACK 후 `3/8` 유실(`30초` 리스 타임아웃, 사용자 안내 부재) | `ChannelWorkerPool` 내 **룸별 FIFO 직렬 큐**(교착 방지 락 순서) + 실패 시 Discord(`PATCH @original`) / Slack(`chat.postMessage`) 짧은 살균 실패 안내 전송 (`room_burst_eight_messages_serializes_in_order_and_worker_pool_survives_panic`) | **Pass 2c 수정 완료** |
| **워커 패닉 가드** | 강화 (Round 3 §3) | 워커 스레드에 `catch_unwind` 부재로 패닉 시 스레드 영구 소실 위험 | `std::panic::catch_unwind(AssertUnwindSafe(...))` 래핑, 마스킹 stderr 로그, RAII `RoomCompletionGuard` 해제 (`room_burst_eight_messages_serializes_in_order_and_worker_pool_survives_panic`) | **Pass 2c 수정 완료** |
| **R3-L1** | Low | 기본값(`JEO_BOT_HOME` 미설정) 시 `jeo-bot-tmp-<pid>` 사용으로 스테일 정리 실패 | `resolve_prompt_tmp_dir`가 공용 `~/.jeo-bot/tmp`(또는 `HOME` 미설정 시 `<temp_dir>/jeo-bot-tmp`) 사용 + 심볼릭 링크 거부·`0700` 권한 (`unset_jeo_bot_home_uses_shared_tmp_dir_and_sweeps_stale_files`, `test/npm-cli.test.mjs`) | **Pass 2c 수정 완료** |
| **R3-L2** | Low | `ptb`/`canary` Discord 도메인 및 `/api/v10/webhooks/...` 미마스킹 | `has_webhook_secret_url`을 `discord.com`, `discordapp.com`, `ptb.*`, `canary.*`, `/api/v<N>/` 접두어로 확장 (`redact_secrets_redacts_discord_and_slack_webhook_urls`, `test/npm-cli.test.mjs`) | **Pass 2c 수정 완료** |
| **R3-L3** | Low | `200` ACK 이후 진행 중인 턴 도중 서버 갑작 종료 시 유실 및 중복 기록 잔존 | 영속 백그라운드 재실행 큐 미도입(단순성 유지); `docs/CHANNELS.ko.md` 및 정직한 검증 경계에 명시 | 문서화 완료 (알려진 한계) |
| **R3-L4** | Low | Discord 즉시 실패/`NO_REPLY` 시 `DELETE`/`PATCH`가 `type: 5` flush보다 앞설 가능성 | HTTP `200` ACK(`type: 5`/`accepted: true`)를 소켓에 **기록·flush한 뒤에야** 워커 게이트 해제 (`discord_type5_flushes_before_immediate_failure_or_quiet_callback`) | **Pass 2c 수정 완료** |
| **R3-L5** | Low | `channel listen`이 빈 채널 첫 메시지를 건너뛰고 실패 턴을 재시도하지 않음 | 빈 채널 초기 폴링 시 센티널 `"0"`/`"0.0"` 저장, 턴+응답 성공 후에만 이벤트 기록·커서 전진 (`polling_empty_channel_seeds_sentinel_and_answers_first_message`, `polling_failed_turn_does_not_advance_cursor_and_retries_on_next_poll`) | **Pass 2c 수정 완료** |
| **R3-L6** | Low | `CHANNELS.md`의 `10초` 데드라인 범위 및 ACK 후 재시도 서술 부정확 | `10초` 읽기 + `1초` 슬롯 선반환 드레인, 룸별 FIFO 직렬화, 살균 실패 안내 및 `R3-L3` 종료 한계를 EN/KO 문서에 정확히 반영 | **Pass 2c 수정 완료** |

---

## 표 7 — 스마트 라우터 및 호환 프록시 평가 (Item 60)

Round 2 독립 검증 시 커밋 `b969aa2` 릴리스 바이너리(`sha256: 4622ba64bb85a1d6398d5a6c862df7d297b486aac98ef02a607b4f2878874cd9`)와 로컬 인증된 `claude-cli` 세션(계정은 불리언 일치 여부만 확인, 이메일·토큰 미기록)으로 측정했습니다.

| 점검 항목 | 엔드포인트 / 시나리오 | 결과 | 소요 시간 / 근거 |
|---|---|---|---|
| 라이브 `ask --provider router` | `17*23` → `391` | PASS | **2.3초** (`latency_ms: 2034`), `dry_run: false`, `49/49` 예산 토큰, `claude-cli` / `claude-sonnet-5-6`, 폴백 `0`회 |
| OpenAI 프록시 단건 | `POST /v1/chat/completions` (`12*12` → `144`) | PASS | **2.3초**, 폴백 `0`회 |
| OpenAI 프록시 2턴 | `POST /v1/chat/completions` (`ZEBRA-42`) | PASS | **2.3초**, `Your codename is ZEBRA-42.` |
| Anthropic 프록시 단건 | `POST /v1/messages` (`x-api-key`, `15*15` → `225`) | PASS | **2.3초**, 폴백 `0`회 |
| Anthropic 프록시 2턴 | `POST /v1/messages` (`ZEBRA-42`) | PASS | **2.3초**, `Your codename is **ZEBRA-42**.` |
| 봇 프록시 2턴 | `model: "bot:assistant"` (`ZEBRA-42`) | PASS | **2.3초**, `Your codename is ZEBRA-42.` |
| 무응답 HTTP 기본 라우트 폴백 | `6초` 제한 + 즉시 폴백 | PASS | **3.0초** (첫 호출에서 폴백 성공) |
| 무응답 `claude-cli` 기본 라우트 폴백 | `8초` 제한 + `2초` 폴백 | PASS | **5.2초** (첫 호출에서 폴백 성공) |
| 패리티 / 패키지 / 스캔 | `check-rattle-parity`, `check-package`, 개인정보·외부 오케스트레이터 | PASS | `58` 체크 (`rattleCompilerExecuted: false`), `79` 파일, 개인정보 **0건**, 외부 오케스트레이터 **0건** |

### Round 1 (`ebac791`) → Round 2 (`b969aa2`) → Pass 1c 종결 추적표

| ID | Round 1 / 2 요약 | 조치 내용 | 상태 |
|---|---|---|---|
| **H1** | `claude-cli`가 이전 대화 턴을 버림 | `req.messages`를 대소문자 보존 닫힘 태그 이스케이프(`</turn>`, `</conversation-history>`)와 함께 stdin 직렬화 | **Fixed (Round 2 검증 완료)** |
| **M1** | 무응답 기본 라우트가 전체 데드라인 소진 | 홉별 50% 예산 예약 (`compute_hop_budget`) | **Fixed (Round 2 검증 완료)** |
| **M2** | 라우터/프록시 `30초` 고정 타임아웃 | 기본 `120초` 상향 + `router.json` `default_timeout_secs` + `JEO_BOT_ROUTER_TIMEOUT_SECS` | **Fixed (Round 2 검증 완료)** |
| **M3** | Claude 한도·결제·API 오류 미폴백 | 재시도 가능 CLI 패턴 확장 (JSON + stderr, 곡선 아포스트로피) | **Fixed (Round 2 검증 완료)** |
| **M4** | 도구·비텍스트 블록을 무음 폐기 후 `200` 반환 | `400 unsupported_feature` 차단 및 텍스트 전용 프록시 정직 문서화 | **Fixed (Round 2 검증 완료)** |
| **L1–L12** | 에코 차단, 마스킹 전 분류, `402`/`404`, `OLLAMA_HOST`, `setup` 가드, 빈 봇 스킵, `router-config` 리스, 명시적 라우트 헬스, `--model` 가드, SDK 오류/역할, 버퍼형 SSE 문서, 16슬롯 제한 | 12건 모두 수정 및 Round 2 검증 완료 (`L13`은 `v0.3.0`에서 수정 완료) | **Fixed (Round 2 검증 완료)** |
| **N1** | 레거시 `bot.json`에 저장된 `model` 때문에 라우터 봇이 매번 실패 | `create`/`edit`/`ask`의 명시적 `--provider router --model <m>` 차단, `edit --provider router` 시 모델 자동 해제, `jeo-bot-bots`/`proxy.rs`에서 라우팅 전 저장 모델 제거(`router.rs`는 차단 제거) | **Pass 1c 수정 완료** |
| **N2** | 추가 Claude 제한 문자열(`session limit`, `usage limit`, `monthly spend limit`, `out of usage credits`, `limit reached`) | `is_retryable_cli_error_raw`에 추가 및 단위/심 폴백 테스트 보강 | **Pass 1c 수정 완료** |
| **N3** | 16슬롯 포화 시 `900 KB` 프록시 본문이 `503` 대신 TCP RST 수신 | `503` 경로에 슬롯 선반환 `1초` 제한 드레인(`DRAIN_REJECT_MAX_BYTES = 1 MiB`) + `shutdown(Shutdown::Write)` 적용 | **Pass 1c 수정 완료** |
| **N4** | 읽기 전용 `GET /v1/models`, `GET /v1/router/status`가 16개 완료 슬롯에 막힘 | 슬롯 제한을 `POST /v1/chat/completions`, `POST /v1/messages`로 한정 | **Pass 1c 수정 완료** |
| **R1** | `room post --model <m>`이 라우터 봇 핸드오프 루프에서 조기 반환되어 `running`/`queued` 고착 유발 | 명시적 `--provider router --model` 사전 차단 + 룸 내 라우터 봇은 `fail_handoff`(`DeadMail`)로 기록해 후속 멘션 봇이 계속 실행되도록 수정 (`room_post_model_with_router_bot_fails_handoff_cleanly_and_runs_subsequent_bots`) | **`v0.3.0` 수정 완료** |
| **R2** | `claude-cli` `"Credit balance too low"` (`"is"` 누락) 오류 미폴백 | `is_retryable_cli_error_raw`에서 `"credit balance"` 대소문자 무시 매칭으로 확장 (`is_retryable_cli_error_raw_matches_credit_balance_variants`) | **`v0.3.0` 수정 완료** |
| **L13** | `npm-publish.yml` 최상위 `id-token: write`, `npm@latest` 미고정, `npm/cli#9969` 실패 안내 부재 | `id-token: write`를 `publish` 잡으로 한정, `npm@12.2.3` 고정, 실패 메시지에 `npm/cli#9969` 및 로컬 2FA 폴백 명시 | **`v0.3.0` 수정 완료** |

---

## 정직한 검증 경계

- **Rattle / AnTT 증명 실행 여부**: `rattle`/`antt` 컴파일러는 x86-64 Linux, AVX2, 32 GiB RAM, Bazel이 필요하므로 Apple Silicon(`arm64`) macOS에서는 **실행하지 않았습니다**(`rattleCompilerExecuted: false`). 정적 패리티 검증(`node scripts/check-rattle-parity.mjs`)과 Rust 미러 런타임 테스트(`cargo test --workspace`, `jeo-bot policy verify`)만 통과한 상태입니다.
- **목 서버 테스트 vs 외부 실제 Discord/Slack API 전달**: Round 3 및 Pass 2c 검증은 로컬 루프백 목 HTTP 서버(및 외부 전송 없는 라이브 `claude-cli` 턴)를 대상으로 수행했으며 실제 외부 Discord/Slack 서버로는 요청을 보내지 않았습니다.
- **갑작스러운 서버 종료 (`R3-L3`)**: `200` ACK 이후 백그라운드 턴이 실행 중인 상태에서 `jeo-bot serve`가 중단되면 해당 턴은 유실되며 `channel_events` 기록이 남아 재시작 후 동일 이벤트 재전송은 중복으로 처리됩니다.
- **릴리스 드리프트 (`M1`) — `v0.2.0`에서 종결 (Closed in `v0.2.0`)**: `v0.2.0` 릴리스(`release/v0.2.0`, 태그 `v0.2.0`, 4-OS GitHub Release 바이너리, npm `jeo-bot@0.2.0` 라이브 배포)로 기존 `v0.1.0`(`43bf048`) 드리프트를 해소했습니다.
- **외부 오케스트레이터 완전 분리**: `652910d` 기준으로 `jeo-bot`은 외부 오케스트레이터 백엔드 결합이 없습니다(`orch backends`는 `tmux`와 `headless`만 제공, `import --source <dir>`는 범용 이식형 가져오기).
- **Zero-`unsafe` 타임아웃 정책 (`L4`)**: 11개 전체 크레이트의 `#![forbid(unsafe_code)]`를 지키기 위해 원시 libc `killpg` 대신 직접 자식 종료·회수와 500 ms 파이프 드레인 상한을 사용합니다.
