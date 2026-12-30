# 자가진화 아키텍처

> **형식 검증 정직성 고지**: `rattleCompilerExecuted: false`. `node scripts/check-rattle-parity.mjs`는 `rattle/crates/*`와 `crates/jeo-bot-policy` 간의 정적 패리티만 검사하며, 실제 `rattle`/`antt` 형식 증명은 x86-64 Linux + Bazel 환경에서만 실행 가능합니다.

## 저장소 분리 (`state.db` v10 + `kg.db` v1)

- `~/.jeo-bot/state.db` (`user_version = 10`)에는 작업과 대기열 이벤트(`tasks`, `task_events`, `options_json`)가 저장됩니다. `bot_leases.lease_epoch`, `state_meta.pending_wal_scrub`, `bot_audit_events.task_id`, `tasks.kg_episode_id`와 채팅 세션, 팀 실행, 페어링한 기기 정보도 함께 저장됩니다. 이전 버전 데이터베이스는 JeoBts가 열 때 업그레이드됩니다. 팀 테이블은 [아키텍처](./ARCHITECTURE.md)에서 확인할 수 있습니다.
- `~/.jeo-bot/kg.db` (`user_version = 1`)는 물리적으로 분리된 WAL 저장소로 `busy_timeout = 10000` → `journal_mode = WAL` → `synchronous = NORMAL`, `foreign_keys = ON`, `secure_delete = ON`, `auto_vacuum = INCREMENTAL`, `wal_autocheckpoint = 1000`, `journal_size_limit = 8388608`, `max_page_count = 65536`(256 MiB 하드 상한) 순서로 열립니다.
- 모든 FTS5 인덱스(`kg_fts`, `episodic_fts`, `code_chunks_fts`, `skill_catalog_fts`)는 SQLite 트리거 전용으로 동기화되며 Rust 코드에서 직접 `DELETE FROM <fts>`를 실행하지 않습니다.
- `jeo-bot-kg`는 `rusqlite`(bundled)만 의존하며 `ureq` 의존성이 전혀 없습니다. 임베딩·리랭크는 trait(`EmbeddingProvider`, `RerankClient`)으로 주입합니다.

## 선택적 로컬 데몬 가정

모델 라우터, 툴 게이트, 검색 기능은 기본적으로 JEV를 호출하지 않습니다(`~/.jeo-bot/jev.json`, `mode: "off"`). [봇 팀](./TEAM.ko.md)에는 별도 스위치가 있습니다. 팀을 켜면 `jbs team jev off`를 실행하지 않는 한 어떤 봇이 맞는지 `qev-gateway`에 묻습니다. JEV가 없는 오프라인 환경에서도 정상 폴백합니다.
- `qev-gateway`: `http://127.0.0.1:8017/v1/systemone` (`--concurrency 1`, 단일-플라이트 우선순위 벌크헤드 보호)
- `bge-m3-embed`: `http://127.0.0.1:18018/v1/embeddings` (`-np 2` 세마포어, head 65% / tail 35% 압축, HTTP 400 절반 예산 1회 재시도)
- `bge-reranker-v2-m3`: `http://127.0.0.1:18019/v1/rerank` (logit 시그모이드 보정 + 결정론적 부정 극성 필터)
- 선택적 `open-ontologies` MCP 브리지: 기본 비활성, 미구성 시 `McpError::Unavailable` 반환.

## 런타임 연결 완료 vs 라이브러리 준비 상태 (정직한 현황)

**현재 배포 CLI/런타임에 연결됨:**
- `memory add`가 사실을 `kg.db`(`kg_episodes`, `kg_entities`, `kg_vectors` `hash-ngram-v1`)에 미러링합니다.
- `ask`가 대기 중인 `pending_kg_forget`을 선적용하고, 6단계 KG 하이브리드 검색(`state.db` 메모리 ID를 KG 엔티티 ID로 전달하지 않음), 로컬 스킬의 `SkillOutcomeHook` 텔레메트리 기록, 봇별/톰스톤 검증 `EpisodicTurnHook`, `kg_episodes` 기록을 수행합니다.
- `memory compact`가 `AutoCompactMemoryHook`(`PostCompact`)을 호출합니다.
- `memory forget`은 `state.db` `state_meta`의 `pending_kg_forget:*` 영속 마커로 fail-closed 동작하며, `kg.db`(봇 범위 한정, LIKE 와일드카드 미사용, 온톨로지 타입/술어/스냅샷, `tool_output_recall.cmd`, `kg_episodes.source_ref`, `.quarantine/` 포함) 삭제 성공 후에만 `state.db` 행을 삭제합니다.
- `JevRuntimeMode::Shadow`는 `jev_shadow_log` 기록만 수행하며 라우팅·사고수준·툴 게이트·`evaluate-run` 재시도 동작을 절대 바꾸지 않습니다.
- `route-worker`는 요청이나 그 한 부분에 어떤 팀 봇이 맞는지, 그리고 요청에 여러 작업이 들어 있는지를 JEV에 묻습니다. 제한 시간은 300ms입니다. 주소는 `jev.json`의 `qev_gateway_url`에서 읽으며 루프백 주소만 허용합니다. 응답이 없으면 팀의 단어 규칙으로 정합니다. 모드는 `jev.json`이 아니라 팀 설정(`jbs team jev off|watch|assist|strict`)을 따릅니다. 비교 결과는 요청 본문을 빼고 `jev_shadow_log`에 기록되며, `jbs team report`로 읽을 수 있습니다.
- 사고수준 우선순위는 `session > bot > global`(`--thinking max`가 봇 `low`를 덮어씀)이며, 봇 `thinking`은 `auto`/JEV 자동 선택만 제한합니다.
- 손상된 `jev.json`은 `off`로 조용히 폴백하지 않고 `ask`/라우터/`authorize_tool_guarded`에서 명시적 오류를 반환합니다.
- `jbs evolve` 명령은 봇 존재 여부를 검증하며, `skill approve`는 디스크 `content_sha256` 일치 검증(미존재 시 거부), `skill retire`는 DB `quarantined_at` 경과일만 사용합니다.

**웹 대시보드, 옵트인 CUA 게이트 및 유휴 P2 평가:**
- `jbs ui` Orca 3-영역 웹 대시보드 내 4개 전용 자가진화 · JEV 뷰(`스킬 승인`, `지식·온톨로지`, `JEV 라우팅·압축`, `브라우저·CUA`): `/api/ui/evolve/{overview,jev,ontology,skills,cua}` REST, CSRF 보호 POST(`ontology/rollback`, `skills/decision`, `skills/restore`), 봇 범위 짧은 WAL 읽기 SSE(`GET /api/ui/events?bot=<slug>`, `snapshot.evolve`/`evolve_update`), 모든 변경 POST의 `X-Jeo-Csrf-Token` 강제, 해시 기반 확인 체크박스, 쓰기 경계·출력 `sanitize_for_storage_and_display` 마스킹, `textContent` 전용 한/영 다크/라이트 카드.
- 엔드포인트별 공유 `Arc<JevRouter>` 기반 실시간 `route-model`(P1) 및 `gate-tool`(P0) `Receipt v2` 감사·스냅샷 기록(서킷 브레이커 실패 횟수 턴 간 누적, `JevRuntimeMode::Shadow`는 라우팅·게이트 결과를 절대 바꾸지 않음). `route-model`은 `bots/src/router.rs`, `orch/src/proxy.rs`에서 실행되며, `gate-tool`은 `jbs mcp call`, `/rpc` `mcp.call`·`tool.gate`, `BotOrchestrator::call_open_ontologies_op`, 그리고 `gate_tool != off` 및 `cua.enabled = true`일 때 CUA `ToolGate`에서 실행됩니다.
- 실시간 연결된 옵트인 브라우저 / CUA 정책 게이트(`jbs evolve cua-eval`, `/rpc` `cua.evaluate`, `BotOrchestrator::authorize_cua_action`; 기본 `cua.enabled = false`): 옵트인 검사 → 강화된 `CuaRiskEvaluator`(전 앱 `type` 스캔, 위험 명령 및 미모델링 터미널 키 편집 스티키 taint) → 실시간 `ToolGate`(봇 단위 속도 제한·텍스트/taint 버퍼를 모든 세션에서 공유) → 세션별 `LoopGuard`(설정 실시간 반영) → `owner_confirmed: true`일 때도 중첩 청크(`<= 5` 청크, `3584`자 + `512` 중첩, 최대 `16_384`자) 전부를 검사하며 전체 정규화 페이로드를 `Receipt v2`에 바인딩하는 Jev `P0 enforce`(shed/타임아웃/초과 크기/영수증 저장 실패 시 fail-closed). 평가 0건 시 `null`(`0/0 (n/a)`)로 정직하게 보고합니다. **외부 OS GUI 드라이버 및 OS GUI 주입 기능은 포함되어 있지 않습니다.**
- 유휴 전용 P2 백그라운드 평가 러너: 제한된 지연 큐(`P2_EVAL_QUEUE_CAP = 64`)로 유휴 태스크 실행기 폴에서 재시도하며, 프로세스 내 `InteractiveTurnGuard`(`tasks.rs`, `ask`, `POST /v1/bots`, `proxy.rs`, `channels.rs`, CLI `ask`/`chat`, `mcp call`) 및 `$JEO_BOT_HOME/runtime/active-turns/` 프로세스 간 락파일(살아 있는 PID 락파일은 경과 시간과 무관하게 절대 삭제하지 않음; dead-PID 또는 손상 파일만 정리; 스키마 변경 없음) 모두를 감지해 양보합니다.
- 한글 토큰 경계 처리: `contains_normalized_key_on_token_boundary`에서 ASCII 영숫자 키 바로 앞 한글을 왼쪽 토큰 경계로 인정(`비번GIRAFFE77`, `암호는GIRAFFE77입니다` 5개 저장소 모두 삭제; `XGIRAFFE77`, `GIRAFFE778`, `tea` → `steak`/`Team`/`# Team`/`Instead` 보존).
- 비노출 삭제 집계: `jbs memory forget`이 평문 시크릿을 출력하지 않고 추가 삭제된 `state.db` 사실 개수(`removed_count` / `additional_removed`)를 보고.

**라이브러리 준비 상태 (후속 연결 대상):**
- `JevOperation::Moderate`(`P0 moderate`): 정책/열거형 예약만 존재하며 배포된 런타임에는 아직 자동 호출자가 연결되지 않았습니다.
- 실시간 도구 실행 결과의 자동 `tool_output_recall` 캡처.
- 자동 스킬 초안 작성 및 샌드박스 승격 제안 생성기.
- 외부 `open-ontologies` MCP 브리지 자동 호출(어댑터 구현 완료, 기본 비활성).

## CLI (`jbs evolve`)

- `jbs evolve status [--bot <slug>] [--json]`
- `jbs evolve cua-status [--bot <slug>] [--limit <n>] [--json]`
- `jbs evolve cua-eval <bot> [--action <act> ... | --input-json <json>] [--json]`
- `jbs evolve kg stats [--bot <slug>] [--json]`
- `jbs evolve kg search <bot> <query> [--budget <chars>] [--json]`
- `jbs evolve kg ontology <bot> [--json]`
- `jbs evolve kg rollback <bot> --version <n> [--json]`
- `jbs evolve kg export-turtle <bot>`
- `jbs evolve skill list [--bot <slug>] [--json]`
- `jbs evolve skill quarantine <bot> <skill> [--reason <text>] [--json]`
- `jbs evolve skill restore <bot> --batch <id> [--json]`
- `jbs evolve skill approve <bot> <skill> --confirm-owner [--json]`
- `jbs evolve skill retire <bot> <skill> --confirm-owner [--json]`
- `jbs evolve jev status [--json]`
- `jbs evolve jev shadow-report [--json]` (팀의 선택 결과를 보려면 `jbs team report [--json]`을 사용합니다)
- `jbs evolve code index <bot> [--json]`
- `jbs evolve code search <bot> <query> [--limit <n>] [--json]`

`skill approve`와 `skill retire`는 명시적 `--confirm-owner` 없이 fail-closed 됩니다(`retire`는 DB `quarantined_at` 기준 경과일 계산).
