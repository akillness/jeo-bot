# 평가 및 벤치마크 리포트

[English](./EVALUATION.md) · [한국어](./EVALUATION.ko.md)

이 문서는 `jeo-bot`의 실동작 검증 결과, 토큰 최적화 측정치, 멀티 프로세스 SQLite 동시성 벤치마크, 그리고 독립 Claude 교차 리뷰 지적사항 조치 현황을 기록합니다.

- **Round 1 실동작 평가 대상**: 커밋 `f7766c5` (`claude-opus-5-6`, 로컬 `claude-cli` + `CLAUDE_CONFIG_DIR`)
- **Pass 1 수정 대상**: 커밋 `e972c6c` (`H1`, `H2`, `M2`–`M6`, `L1`–`L9` 조치) 및 커밋 `652910d` (독립 실행 런타임 분리)
- **Round 2 독립 재검증**: 커밋 `ca29437` — **Critical 0 / High 0 / Medium 3 / Low 13** (Round 1 코드 지적 전체 수정 확인; Pass 2 Discord/Slack 보안·SSRF·HMAC/Ed25519·환경 격리 및 `40×5` 동시성 통과; `M1` 릴리스 드리프트는 소유자 승인 대기)
- **Pass 2b 수정 대상**: 현재 `main` (`R2-M1`..`R2-M3` 및 `R2-L1`..`R2-L13` 조치 완료, **Round 3 대기 중**)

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

> **Round 2 Claude 실연동 (`ca29437`, `claude-opus-5-6`)**: `ask` **2.68초**(`dry_run: false`, `2 + 3 = 5` 정답 확인); `PromptBudgetStats` `3829 → 88` 토큰(**3741 절감, 97%**, `toon_skills_used: 1`, 합성 스킬); 2-봇 `room post` **7.77초**(응답 2건, 핸드오프 3건: 2 `done`, 1 `quiet`, 최대 hop 2); 병렬 `init` 20회 호출 5/5 성공; 외부 오케스트레이터 및 추적 파일 개인정보 grep **0건**.

`e972c6c`에서 해결한 근본 원인: 기존 `StateDb::with_savepoint`는 `conn.is_autocommit()` 상태에서 지연(deferred) `SAVEPOINT`를 시작해 읽기→쓰기 락 승격 시 `busy_timeout`을 무시하고 즉시 `SQLITE_BUSY`로 실패했습니다. 이제 최외곽 쓰기 트랜잭션은 `BEGIN IMMEDIATE`를 사용(중첩 시에만 `SAVEPOINT`), `busy_timeout = 10000`을 `journal_mode = WAL`보다 먼저 적용하며, 프로세스 간 룸 리스 경합은 지터 백오프로 직렬화하고 오류 경로에서 `fail_handoff`를 호출해 `running` 고착을 방지합니다.

---

## 표 4 — 독립 Claude 교차 리뷰 지적사항 추적표

| ID | 심각도 | Round 1 지적 내용 (`f7766c5`) | Pass 1 수정 내용 및 회귀 테스트 | Round 2 상태 |
|---|---|---|---|---|
| **H1** | High | `memory forget` 이후에도 Core 사실이 `MEMORY.md`/`memory/archive.md`에 남아 프롬프트에 계속 주입됨 | `memory:{slug}` 리스 아래 `remove_memory_lines_matching`으로 두 파일에 대한 **파일별 원자적 임시파일+rename 쓰기 2회**를 수행하며 프롬프트 조립 시에도 활성 툼스톤 필터 적용 (`e972c6c`; `memory_forget_removes_core_and_archive_and_remove_bot_purges_db`) | **Fixed** (Pass 2b에서 SHA-256 해시 + `secure_delete` 강화) |
| **H2** | High | 동시 프로세스에서 `database is locked` 다발 및 `running` 핸드오프 1건 고착 | 최외곽 `BEGIN IMMEDIATE`, `busy_timeout=10000`, `synchronous=NORMAL`, 마이그레이션 재검사, 프로세스 간 리스 백오프, 오류 경로 `fail_handoff` 가드 (`e972c6c`; `tests/concurrency.rs`, 표 3) | **Fixed** (`40×5` = `0/200`; 스레드 `serve` 경로는 `R2-M1`) |
| **M1** | Medium | 배포된 `v0.1.0` 태그(`43bf048`)가 현재 `main`보다 구버전 | Round 3 PASS 및 소유자 승인 이후까지 의도적으로 보류 (버전 범프·태그·`npm publish` 미수행) | Open (소유자 승인 대기) |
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

## 표 5 — Round 2 지적사항 및 Pass 2b 조치 추적표 (Round 3 대기 중)

| ID | 심각도 | Round 2 지적 내용 (`ca29437`) | Pass 2b 조치 내용 | 상태 |
|---|---|---|---|---|
| **R2-M1** | Medium (차단) | `serve`의 룸 바인딩 동시 메시지가 `bot_busy_lease_held`로 누락·중복 잠금됨 | 스레드별 `in_proc_leases` 소유권 + `room_post` 지터 백오프 대기, `dispatch_channel_prompt` 오류 전파, 실패 시 `delete_channel_events` 선점 해제 및 멀티스레드 `serve` 회귀 테스트 추가 | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-M2** | Medium (차단) | Discord `type: 2` 3초 초과 및 Slack 동기 실행 지연 | 제한 워커 풀(`8` 워커, 큐 `64`); Discord `application_id`/`token` 검증(`400`) 후 즉시 `type: 5` 반환·백그라운드 `PATCH @original`/초과 `POST`/`DELETE`(`NO_REPLY`), Slack 즉시 `{"ok":true,"accepted":true}` 반환·비동기 `chat.postMessage` | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-M3** | Medium | 공유 레이트 리미트 버킷 및 전체 요청 읽기 데드라인 부재 | `unauth`/`verified` 레이트 리미트 버킷 분리 및 헤더+바디 전체 `10초` 읽기 데드라인(`DeadlineReader`, `408`) 강제 | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L1** | Low | `ask` 강제 종료 시 `$JEO_BOT_HOME/tmp`에 `0600` 프롬프트 파일 잔존 | PID 태깅(`prompt-<pid>-<nonce>.txt`) + 생성 시 죽은 PID/1시간 초과 스테일 파일 자동 정리 (`0700`/`0600` 및 RAII `Drop` 유지) | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L2** | Low | Discord·Slack 웹훅 URL 미마스킹 | `has_webhook_secret_url`로 `discord(app).com/api/webhooks/...` 및 `hooks.slack.com/services/...` 마스킹 | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L3** | Low | Slack `<!subteam^...>` 멘션 미무력화 | `<!everyone>`, `<!channel>`, `<!here>`에 더해 `<!subteam^...>` 및 `<!group>` 이스케이프 | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L4** | Low | Discord가 `NO_REPLY`를 문자열 그대로 반환 | 무음/빈 응답 시 `DELETE .../messages/@original` 호출 | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L5** | Low | `--channel-id` 단독 설정 시 첫 채널 설정으로 폴백 | `select_verified_channel`에서 `allowed_channels` 또는 `channel_id` 강제(불일치 시 `channel_not_allowed`) | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L6** | Low | Slack `app_mention` + `message` 동시 구독 시 중복 실행 | `event_id`와 `slack_msg:{channel}:{ts}` 이중 키 원자적 중복 제거 | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L7** | Low | 미설정 프로바이더 라이브 인그레스가 `[dry-run:np]` 응답 반환 | `validate_channel_live_provider` + `fail_on_unconfigured_provider`로 `503 no_provider_configured` fail-closed | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L8** | Low | `413` 응답 시 본문 미드레인으로 TCP RST 발생 가능 | `write_http_json_and_close`에서 flush, `shutdown(Shutdown::Write)`, 제한 버퍼(512 KiB / 100 ms) 드레인 수행 | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L9** | Low | 환경 변수 이름 검증 오류 시 영숫자 시크릿 값 그대로 출력 | `ChannelPolicyError::InvalidEnvVarName`에서 `value` 필드 제거 | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L10** | Low | `schedule add --delivery discord\|slack` 대상 미지정 허용 | `StateDb::add_schedule_rule` 및 `BotOrchestrator::schedule_add` 양쪽에서 거부 | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L11** | Low | 삭제된 사실 평문이 `.forgotten.json` 및 `state.db` 원시 바이트에 잔존 | SHA-256 해시 툼스톤(기존 평문 호환 읽기+마이그레이션), `PRAGMA secure_delete = ON`, FTS5 `optimize`, 커밋 후 WAL truncate 체크포인트 | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L12** | Low | `channel listen` 첫 폴링 과거 응답, 일시 오류 종료, `--dry-run` 상태 변이 | 첫 폴링은 최신 ID/ts만 시드; 연속 폴링 일시 오류는 경고·대기·재시도(`--once`는 오류 반환); `--dry-run`은 DB 미변경 | Pass 2b 수정 완료 (Round 3 대기) |
| **R2-L13** | Low | README 다이어그램 `SAVEPOINT` 표기, `EVALUATION.md` 원자성 과장 표기 | README 다이어그램을 `BEGIN IMMEDIATE`로 수정, `H1` 표현을 파일별 원자적 임시파일+rename 쓰기 2회로 정정, Round 2 수치 반영 | Pass 2b 수정 완료 (Round 3 대기) |

---

## 정직한 검증 경계

- **Rattle / AnTT 증명 실행 여부**: `rattle`/`antt` 컴파일러는 x86-64 Linux, AVX2, 32 GiB RAM, Bazel이 필요하므로 Apple Silicon(`arm64`) macOS에서는 **실행하지 않았습니다**(`rattleCompilerExecuted: false`). 정적 패리티 검증(`node scripts/check-rattle-parity.mjs`)과 Rust 미러 런타임 테스트(`cargo test --workspace`, `jeo-bot policy verify`)만 통과한 상태입니다.
- **릴리스 드리프트 (`M1`)**: 현재 배포된 `v0.1.0` 태그(`43bf048`)는 `f7766c5`, `e972c6c`, `652910d` 이전 커밋입니다. 버전 범프, 태그 생성 및 npm 배포는 Round 3 통과 및 소유자 승인 이후 진행합니다.
- **외부 오케스트레이터 완전 분리**: `652910d` 기준으로 `jeo-bot`은 외부 오케스트레이터 백엔드 결합이 없습니다(`orch backends`는 `tmux`와 `headless`만 제공, `import --source <dir>`는 범용 이식형 가져오기).
- **Zero-`unsafe` 타임아웃 정책 (`L4`)**: 9개 전체 크레이트의 `#![forbid(unsafe_code)]`를 지키기 위해 원시 libc `killpg` 대신 직접 자식 종료·회수와 500 ms 파이프 드레인 상한을 사용합니다.
