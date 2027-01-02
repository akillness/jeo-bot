# 자가진화 JeoBts를 위한 클라우드 / 하이브리드 아키텍처

[English](./CLOUD_HYBRID.md) · [한국어](./CLOUD_HYBRID.ko.md)

> **상태**: 아키텍처 설계 및 보안 계약 문서입니다(원격 릴레이 런타임은 아직 연결되지 않음). 현재 배포본은 단일 호스트에서 루프백 전용 JEV 엔드포인트와 Tailscale Serve 모바일 접근으로 동작합니다. [자가진화 아키텍처](./SELF_EVOLVING.ko.md)와 [호스팅 안내](./HOSTING.ko.md)를 참고하세요.
>
> **형식 검증 정직성 안내**: macOS `arm64` 환경에서는 `rattleCompilerExecuted: false`입니다. `rattle/crates/*`와 `crates/jeo-bot-policy` 사이의 정적 패리티는 `node scripts/check-rattle-parity.mjs`로 검사하며, `rattle`/`antt` 컴파일러 기반의 기계적 증명은 x86-64 Linux + Bazel 환경이 필요합니다.

이 문서는 JeoBts의 경량 의존성 원칙(`ureq`만 사용, `tokio`/`reqwest`/`hyper`/`axum` 미사용), `#![forbid(unsafe_code)]`, 루프백 우선 보안 정책, 프라이버시 경계를 유지하면서 자가진화 루프를 **클라우드 / 하이브리드 환경**으로 확장하는 설계를 정리합니다.

## 1. 이중 역할: 로컬 호스트와 클라우드 노드의 Router + Worker

하이브리드 JeoBts 배포는 가벼운 **조정 / 라우팅**과 **실행 / 로컬 추론**을 분리합니다.

| 역할 | 기본 배치 | 책임 | 보유 / 저장 데이터 |
| --- | --- | --- | --- |
| **로컬 호스트 (기본 소유자)** | Mac, Windows PC, Linux 워크스테이션 | 전체 소유자 권한, 대화형 CLI/UI, 로컬 워크스페이스 파일 편집, 로컬 `state.db` + `kg.db`, 선택형 로컬 System-1 데몬(`qev-gateway`, `bge-m3-embed`, `bge-reranker-v2-m3`) | 원본 `state.db` (`user_version = 11`), `kg.db` (`user_version = 1`), `daemon.token`, 제공자 API 키 |
| **클라우드 노드 (릴레이 / 워커)** | 사설 VPS / tailnet 노드(Funnel로 공개 금지) | 상시 아웃바운드 기반 제어 평면 릴레이, 원격 팀/워크스페이스 봇 워커 실행, 시각적 모니터링 화면, 비식별화된 P2 평가 큐 처리 | 임시 릴레이 큐, 범위 제한 세션 토큰, 동기화된 팀/워크스페이스 명세, 비식별화 텔레메트리 스냅샷 |

두 노드 모두 **Router**(정책 및 선택형 JEV `route-model` / `route-worker` 기반 작업 배정) 또는 **Worker**(`bot_leases.lease_epoch` 기반 작업 실행)로 동작할 수 있으며, 엄격한 리스 펜싱(lease fencing)으로 연결이 끊긴 노드가 최신 상태를 덮어쓰지 못하게 합니다.

## 2. 팀 수준 및 워크스페이스 수준 봇 전문화 동기화

원본 비밀값이나 전체 로컬 경로를 노출하지 않고 로컬/클라우드 노드의 봇 전문화를 일치시킵니다.

- **팀 수준 전문화**: 봇 슬러그, 역할 설명, 라우팅 키워드, 허용 도구 클래스, 사고 수준 상한(`session > bot > global`), 팀 JEV 모드(`off | watch | assist | strict`) 같은 선언적 매니페스트를 동기화합니다.
- **워크스페이스 수준 전문화**: 절대 파일 경로 대신 논리 워크스페이스 ID에 활성 스킬(`SKILL.md` + `content_sha256`), 저장소 범위 코드 인덱스 메타데이터, 정책 오버레이를 바인딩합니다(연결된 원격 기기에는 `~/notes`, `.../project` 같은 축약 경로만 표시).
- **충돌 해결**: 결정론적 `lease_epoch`와 SHA-256 내용 다이제스트로 판단합니다. 동기화 및 스킬 승인 시 `content_sha256`이 없거나 불일치하면 fail-closed로 거부합니다.
- **비밀값 미복제**: 제공자 API 키, `~/.jeobts/daemon.token`, `~/.jeobts/service.env`는 동기화 경계를 절대 넘지 않습니다.

## 3. 시각적 모니터링 제어 평면과 실시간 설정 / 수정 적용

하이브리드 제어 평면은 [Web UI](./WEB_UI.ko.md#전문가용)의 전문가용 4개 화면(**스킬**, **기억**, **화면 제어**, **JEV**)을 통합 모니터링 표면으로 제공합니다.

- **읽기/텔레메트리 스트림**: 봇 범위의 짧은 WAL 읽기 스냅샷(`snapshot.evolve` / `evolve_update`), `jev_shadow_log` 비교 기록, `jbs team report` 지표, 서킷 브레이커 상태, P2 평가 큐 깊이를 표시합니다.
- **실시간 설정 / 수정 적용**: 스킬 격리·복원, 온톨로지 롤백, JEV 모드 변경, 안전한 파라미터 수정 등은 아래 항목을 포함한 해시 바인딩 제안으로 전달됩니다.
  1. 대상 봇 슬러그와 워크스페이스 ID
  2. 기대 기준 해시 / 온톨로지 버전
  3. 정규화된 페이로드 SHA-256(`canonical_json_string`)
  4. 범위 제한 권한 등급(5절 참고)
- **Fail-closed 적용**: 로컬 호스트의 현재 `content_sha256`, `lease_epoch`, 또는 온톨로지 버전이 제안의 전제 조건과 일치하지 않으면 파일이나 DB를 변경하지 않고 충돌로 거부합니다.

## 4. 아웃바운드 전용 Pull / Relay 모델

JeoBts는 경량 동기 HTTP 스택과 엄격한 네트워크 노출 차단 원칙을 유지합니다.

- **동기 `ureq` 전용**: `tokio`, `reqwest`, `hyper`, `axum` 의존성을 추가하지 않습니다. 호스트/워커 동기화는 제한된 아웃바운드 HTTPS pull / long-poll 루프(`ureq` + `policy_gate`와 정렬된 지수 백오프)로 동작합니다.
- **Tailscale Funnel 금지**: [HOSTING.ko.md](./HOSTING.ko.md)에 명시된 대로 `tailscale funnel`로 공용 인터넷에 열지 않습니다. 하이브리드 통신은 사설 tailnet(`tailscale serve`) 또는 명시적 신원 확인이 적용된 사설 HTTPS 릴레이 내부에서만 이루어집니다.
- **로컬 호스트 인바운드 리스너 없음**: 로컬 호스트는 계속 `127.0.0.1`(기본 포트 `4789`)에만 바인딩합니다. 클라우드 노드는 로컬 PC의 닫힌 포트로 역접속하지 않고, 로컬 호스트가 대기 중인 작업·원격 승인·설정 제안을 아웃바운드로 가져옵니다.
- **CSRF 및 로컬 오리진 보호**: 변경을 수행하는 로컬 `/api/ui/*` 경로는 계속 `X-Jeo-Csrf-Token`을 강제하며, `/rpc`와 `/v1/*`는 기존 `public_origin_forbidden` 검사를 유지합니다.

## 5. 범위 제한 원격 HITL 진화 승인

현재 연결된 원격 기기는 대화와 작업 확인만 가능하며, 진화 변경(`approve`, `restore`, `rollback`)은 로컬 소유자 컴퓨터에서만 실행할 수 있습니다([내 기기](./HOSTING.ko.md#연결한-기기에서-할-수-있는-일) 참고). 하이브리드 설계는 전체 로컬 소유자 설정과 엄격히 분리된 **범위 제한 원격 HITL 진화 승인**을 정의합니다.

| 기능 | 연결된 기기(기본값) | 범위 제한 원격 진화 승인자(옵트인) | 로컬 소유자(`127.0.0.1`) |
| --- | --- | --- | --- |
| 진화 텔레메트리, shadow 리포트, 상태 조회 | 허용 | 허용 | 허용 |
| 스킬 승인(`skill approve`) | 불가 | **해시 바인딩 전용** (`content_sha256` + `bot` + 만료) | 허용 (`--confirm-owner`) |
| 스킬 격리(`skill quarantine`) | 불가 | **해시 바인딩 전용** (이전 상태 + 배치 ID) | 허용 |
| 온톨로지 롤백(`kg rollback`) | 불가 | **해시 바인딩 전용** (대상 `version` + 스냅샷 해시) | 허용 |
| 스킬 영구 은퇴(`skill retire`) | 불가 | 불가 | 허용 (`--confirm-owner`) |
| API 키, `jev.json`, Tailscale/릴레이 허용 목록, 채널, 봇, 팀 설정 변경 | 불가 | 불가 | 허용 |

모든 원격 승인은 1회성·단기 만료·해시 바인딩 영수증으로 검증합니다.
- `action` (`approve` | `quarantine` | `rollback`)
- `bot_slug`, `target_id` (스킬 이름 또는 온톨로지 버전)
- `expected_hash` (디스크 상의 `content_sha256` 또는 스냅샷 SHA-256)
- `approver_device_id`, `issued_at`, `expires_at`

제안 생성과 실행 사이에 디스크 파일이나 온톨로지 스냅샷이 바뀌면 승인은 fail-closed로 거부됩니다.

## 6. 프라이버시 및 비식별화 경계 (`state.db` vs `kg.db`, 삭제 전파, P2 큐)

하이브리드 동기화는 로컬 저장소와 외부 전송 데이터 사이의 경계를 엄격하게 지킵니다.

1. **물리적 DB 분리 유지**:
   - `state.db` (`user_version = 11`): 작업, 리스, 채팅 세션, `pending_kg_forget:*` 마커, 원본 대화 기록은 **로컬에 유지**합니다.
   - `kg.db` (`user_version = 1`): 엔티티, 에피소드, 온톨로지 스냅샷, FTS5 인덱스, `episodic_turns`는 기본적으로 **로컬에 유지**합니다. 명시적으로 옵트인된 비식별화 요약/매니페스트만 클라우드 노드로 전달합니다.
2. **`pending_kg_forget` 전파**:
   - `memory forget`은 `state.db`의 `state_meta`에 영속적 `pending_kg_forget:*` 마커를 기록하고, `state.db` 행을 지우기 전에 `kg.db`를 먼저 정리합니다(봇 범위, 한글 접두 영문 토큰을 포함한 정확한 토큰 경계 매칭).
   - 하이브리드 모드에서는 동일한 영속 톰스톤 마커를 클라우드 릴레이/워커 캐시로 아웃바운드 전파해, 마커를 해제하기 전에 원격에 남아 있는 잊은 사실·평가 스냅샷·파생 인덱스를 정리합니다.
   - 락, IO, 또는 릴레이 ACK 실패 시 삭제를 조용히 성공 처리하지 않고 대기 상태를 유지하며 fail-closed 처리합니다.
3. **P2 평가 큐 비식별화**:
   - 유휴 시간 전용 P2 백그라운드 평가(`P2_EVAL_QUEUE_CAP = 64`)는 큐 적재 또는 클라우드 전송 전에 `sanitize_for_storage_and_display`를 적용하고 API 키, 토큰, 이메일, 원본 프롬프트 텍스트, 사용자 절대 홈 경로를 제거합니다.
   - `jev_shadow_log` 비교 기록은 [SELF_EVOLVING.ko.md](./SELF_EVOLVING.ko.md)의 현재 `route-worker` 동작과 동일하게 원본 요청 텍스트를 저장하지 않습니다.
4. **원격 OS GUI 주입 금지**:
   - 클라우드 노드에는 OS GUI 주입 권한을 주지 않으며, `cua.enabled`는 기본 `false`로 유지하고 로컬 호스트의 `CuaRiskEvaluator` + `ToolGate` + `LoopGuard` + JEV `P0 enforce` 검사가 계속 최종 권한을 가집니다.

## 7. `jev_policy.rs` URL 검증 및 향후 Rattle 패리티 변경안

### 현재 동작 (이번 작업에서 변경 없음)

`crates/jeo-bot-policy/src/jev_policy.rs`의 `validate_jev_backend_url(kind, url)`은 이번 작업에서 **엄격한 기존 상태를 그대로 유지**합니다.

- 클라우드 백엔드(`JevBackendKind::Api`, `JevBackendKind::GeminiDecision`)는 명시적 포트, IP 리터럴, userinfo, 쿼리, 프래그먼트, 백슬래시, 퍼센트 인코딩 구분자, 경로 순회 없이 정확히 고정된 HTTPS 호스트(`api.typesafe.ai`, `generativelanguage.googleapis.com`)만 허용합니다.
- 로컬 백엔드(`LocalQevGateway`, `LocalDirectLlama`, `LocalBgeEmbed`, `LocalBgeReranker`, `Ollama`, `LmStudio`)는 정확한 루프백 호스트(`127.0.0.1`, `localhost`, `::1`)만 허용합니다.
- 비-HTTP 백엔드(`HarnessSubprocess`, `OfflineFallback`)는 모든 URL을 거부합니다.

릴레이 클라이언트가 없고 `rattle/crates/policy_gate` 명세도 아직 갱신되지 않은 상태에서 `validate_jev_backend_url`을 미리 완화하면 fail-closed SSRF 방어가 불필요하게 약해집니다.

### 제안하는 옵트인 사설 / tailnet HTTPS 허용 목록 (향후 패리티 변경)

아웃바운드 클라우드/하이브리드 릴레이 클라이언트를 구현할 때에는 기존 `validate_jev_backend_url`을 건드리지 않고, `crates/jeo-bot-policy/src/jev_policy.rs`와 `rattle/crates/policy_gate`에 **별도의 명시적 옵트인 헬퍼**를 추가합니다.

```rust
/// 소유자가 명시적으로 설정한 사설/tailnet HTTPS 릴레이 URL을 검증합니다.
/// http://, IP 리터럴, userinfo, 쿼리, 프래그먼트, 백슬래시,
/// 퍼센트 인코딩 구분자/점, 경로 순회, allowed_https_hosts에 정확히 일치하지
/// 않는 호스트(소문자 정확 일치)를 모두 거부합니다.
pub fn validate_jev_relay_url(
    url: &str,
    allowed_https_hosts: &[String],
) -> Result<(), String>
```

Rust와 `rattle/crates/policy_gate`(및 `specs/*.antt`, `proofs/*.antt`, `scripts/check-rattle-parity.mjs`)에 공통으로 필요한 불변식:

1. `allowed_https_hosts`의 기본값은 빈 목록입니다(fail-closed, 원격 릴레이 비활성화).
2. 스킴은 `https://`만 허용합니다(`http://` 폴백 금지).
3. userinfo(`@`), 쿼리(`?`), 프래그먼트(`#`), 백슬래시(`\\`), 공백/제어 문자, `%2e`/`%2f`/`%5c`, `.`/`..` 경로 세그먼트를 금지합니다.
4. IP 리터럴(`169.254.169.254`, RFC 1918 리터럴, IPv6 리터럴)과 와일드카드(`*`)를 금지합니다.
5. 호스트는 `allowed_https_hosts`의 항목과 소문자 기준으로 정확히 일치해야 하며(예: `relay.my-tailnet.ts.net`), 포트는 명시적으로 허용하거나 `443`으로 제한합니다.
6. `crates/jeo-bot-policy/src/verify.rs` 자체 검증에 미허용 호스트 거부 및 정확히 허용된 HTTPS 호스트 통과 단언을 추가합니다.
7. 검증 안내: 향후 `rattle/crates/*`와 `crates/jeo-bot-policy`를 수정할 때는 `node scripts/check-rattle-parity.mjs`와 `cargo test -p jeo-bot-policy`를 실행합니다. 정적 패리티 검사는 형식 증명을 대체하지 않으며 macOS `arm64`에서는 `rattleCompilerExecuted: false`입니다.
