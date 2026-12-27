# 자가진화 아키텍처 (Phase B)

> **형식 검증 정직성 고지**: `rattleCompilerExecuted: false`. `node scripts/check-rattle-parity.mjs`는 `rattle/crates/*`와 `crates/jeo-bot-policy` 간의 정적 패리티만 검사하며, 실제 `rattle`/`antt` 형식 증명은 x86-64 Linux + Bazel 환경에서만 실행 가능합니다.

## 저장소 분리 (`state.db` v5 + `kg.db` v1)

- `~/.jeo-bot/state.db` (`user_version = 5`)는 Stage 1 v4 테이블(`tasks`, `task_events`, `options_json`)을 보존하면서 `bot_leases.lease_epoch`, `state_meta.pending_wal_scrub`, `bot_audit_events.task_id`, `tasks.kg_episode_id`를 추가합니다.
- `~/.jeo-bot/kg.db` (`user_version = 1`)는 물리적으로 분리된 WAL 저장소로 `busy_timeout = 10000` → `journal_mode = WAL` → `synchronous = NORMAL`, `foreign_keys = ON`, `secure_delete = ON`, `auto_vacuum = INCREMENTAL`, `wal_autocheckpoint = 1000`, `journal_size_limit = 8388608`, `max_page_count = 65536`(256 MiB 하드 상한) 순서로 열립니다.
- 모든 FTS5 인덱스(`kg_fts`, `episodic_fts`, `code_chunks_fts`, `skill_catalog_fts`)는 SQLite 트리거 전용으로 동기화되며 Rust 코드에서 직접 `DELETE FROM <fts>`를 실행하지 않습니다.
- `jeo-bot-kg`는 `rusqlite`(bundled)만 의존하며 `ureq` 의존성이 전혀 없습니다. 임베딩·리랭크는 trait(`EmbeddingProvider`, `RerankClient`)으로 주입합니다.

## 선택적 로컬 데몬 가정

모든 네트워크 호출은 기본 비활성(`~/.jeo-bot/jev.json`, `mode: "off"`)이며 오프라인 환경에서도 정상 폴백합니다.
- `qev-gateway`: `http://127.0.0.1:8017/v1/systemone` (`--concurrency 1`, 단일-플라이트 우선순위 벌크헤드 보호)
- `bge-m3-embed`: `http://127.0.0.1:18018/v1/embeddings` (`-np 2` 세마포어, head 65% / tail 35% 압축, HTTP 400 절반 예산 1회 재시도)
- `bge-reranker-v2-m3`: `http://127.0.0.1:18019/v1/rerank` (logit 시그모이드 보정 + 결정론적 부정 극성 필터)
- 선택적 `open-ontologies` MCP 브리지: 기본 비활성, 미구성 시 `McpError::Unavailable` 반환.

## CLI (`jeo-bot evolve`)

- `jeo-bot evolve kg stats|search|ontology|rollback|export-turtle`
- `jeo-bot evolve skill list|quarantine|restore|approve|retire` (`approve`/`retire`는 `--confirm-owner` HITL 플래그 필수)
- `jeo-bot evolve jev status|shadow-report`
- `jeo-bot evolve code index|search`
