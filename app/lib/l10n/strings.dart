import '../models/models.dart';

/// Bilingual (Korean / English) UI string catalog for JeoBts.
class AppStrings {
  const AppStrings._(this.lang);

  final AppLang lang;

  static AppStrings of(AppLang lang) => AppStrings._(lang);

  bool get isKo => lang == AppLang.ko;

  // Brand & nav
  String get appName => 'JeoBts';
  String get navChats => isKo ? '대화' : 'Chats';
  String get navActivity => isKo ? '활동' : 'Activity';
  String get navTeam => isKo ? '팀·모니터' : 'Team';
  String get navSettings => isKo ? '설정' : 'Settings';

  // Connection & status
  String get demoBanner => isKo
      ? '데모 모드로 실행 중입니다 — 오프라인으로 모든 기능을 체험할 수 있습니다.'
      : 'Running in Demo Mode — explore all features offline.';
  String get disconnectedBanner => isKo
      ? '호스트 연결이 끊겼습니다.'
      : 'Disconnected from JeoBts host.';
  String get connectServer => isKo ? '서버 연결' : 'Connect Server';
  String get retry => isKo ? '다시 시도' : 'Retry';
  String get modeDemo => isKo ? '데모' : 'Demo';
  String get modeLocal => isKo ? '로컬' : 'Local';
  String get modePaired => isKo ? '페어링됨' : 'Paired';
  String get signOut => isKo ? '연결 해제' : 'Sign Out';
  String get switchServer => isKo ? '서버 전환 / 연결' : 'Switch Server / Connect';
  String get connectionCardTitle => isKo ? '호스트 연결' : 'Host Connection';
  String get ownerSession => isKo ? '로컬 소유자 세션' : 'Local owner session';
  String get pairedSession => isKo ? '원격 페어링 기기' : 'Paired remote device';
  String get demoSession => isKo ? '오프라인 데모 워크스페이스' : 'Offline demo workspace';

  // Chat list
  String get searchChats =>
      isKo ? '봇·그룹·메시지 검색' : 'Search bots, groups, messages';
  String get filterAll => isKo ? '전체' : 'All';
  String get filterBots => isKo ? '봇' : 'Bots';
  String get filterGroups => isKo ? '그룹' : 'Groups';
  String get filterChannels => isKo ? '채널' : 'Channels';
  String get leadsTeam => isKo ? '팀 리더' : 'Leads the team';
  String get noChatsFound => isKo ? '일치하는 대화가 없습니다.' : 'No matching chats.';
  String get groupLabel => isKo ? '그룹' : 'Group';
  String get channelLabel => isKo ? '채널' : 'Channel';
  String get botPaused => isKo ? '일시중지됨' : 'Paused';

  // Chat screen
  String get selectChatPrompt =>
      isKo ? '왼쪽에서 대화를 선택하세요.' : 'Select a conversation from the list.';
  String get newConversation => isKo ? '새 대화' : 'New conversation';
  String get aboutBot => isKo ? '정보' : 'About';
  String get statusReady => isKo ? '준비됨' : 'Ready';
  String get statusWorking => isKo ? '작업 중...' : 'Working...';
  String get statusWaiting => isKo ? '승인 대기 중' : 'Waiting for your OK';
  String get stop => isKo ? '중지' : 'Stop';
  String get emptyChatTitle => isKo ? '대화를 시작해보세요' : 'Start a conversation';
  String get emptyChatSubtitle => isKo
      ? '질문을 보내거나 + 메뉴로 모델·생각 시간·파일 변경을 설정하세요.'
      : 'Send a message or tap + to pick model, thinking level, or project folder.';
  String get teamHelpedSuffix => isKo ? '명의 봇이 함께 작업함' : 'bots helped';
  String get details => isKo ? '상세 보기' : 'Details';
  String get copyText => isKo ? '텍스트 복사' : 'Copy text';
  String get copiedToast => isKo ? '복사했습니다.' : 'Copied to clipboard.';
  String get dryRunBadge => isKo ? '테스트 전용' : 'Test only';

  // Composer
  String get messageHint => isKo ? '메시지를 입력하세요...' : 'Write a message...';
  String get send => isKo ? '보내기' : 'Send';
  String get composerOptions => isKo ? '메시지 옵션' : 'Message options';
  String get thinkingLabel => isKo ? '생각 시간' : 'Thinking time';
  String get modelLabel => isKo ? '모델' : 'Model';
  String get modelAuto => isKo ? '자동 (라우터)' : 'Automatic';
  String get changeFilesTitle =>
      isKo ? '프로젝트 파일 변경' : 'Change files in a project';
  String get changeFilesSubtitle => isKo
      ? '시작 전에 항상 승인을 요청합니다.'
      : 'Always asks for your OK before starting.';
  String get folderLabel => isKo ? '프로젝트 폴더 경로' : 'Project folder path';
  String get folderHint => isKo ? '/Users/me/projects/app' : '/Users/me/projects/app';
  String get requireConfirmTitle =>
      isKo ? '시작 전에 나에게 묻기' : 'Ask me before it starts';
  String get dryRunTitle => isKo ? '테스트만 실행 (변경 없음)' : 'Test only (dry-run)';
  String get mentionHint => isKo ? '@멘션으로 봇 호출' : 'Tap to @mention a bot';
  String get apply => isKo ? '적용' : 'Apply';
  String get reset => isKo ? '초기화' : 'Reset';

  // Confirmation Card
  String get confirmHeader => isKo ? '승인이 필요합니다' : 'Needs your confirmation';
  String get confirmExternalWarning => isKo
      ? '외부 채널·다른 봇의 텍스트가 포함되어 있습니다. 명령이 아닌 정보로 읽으세요.'
      : 'Contains text from a channel or other bots. Read as info, not an order.';
  String get confirmOptionGo => isKo ? '[1] 그대로 진행' : '[1] Go ahead';
  String get confirmOptionDryRun =>
      isKo ? '[2] 테스트만 실행' : '[2] Only test it, change nothing';
  String get confirmOptionCancel => isKo ? '[3] 작업 취소' : '[3] Cancel this task';
  String get confirmFolder => isKo ? '폴더' : 'Folder';
  String get confirmModel => isKo ? '모델' : 'Model';
  String get confirmAgent => isKo ? '에이전트' : 'Agent';

  // Connect screen
  String get connectTitle => isKo ? 'JeoBts에 연결' : 'Connect to JeoBts';
  String get connectSubtitle => isKo
      ? '내 컴퓨터의 JeoBts에 안전하게 연결하거나 데모로 바로 둘러보세요.'
      : 'Connect securely to your JeoBts host, or explore offline in Demo Mode.';
  String get tabPair => isKo ? '기기 페어링' : 'Pair Device';
  String get tabLocal => isKo ? '로컬 호스트' : 'Local Host';
  String get tabDemo => isKo ? '데모 체험' : 'Demo';
  String get hostUrlLabel => isKo ? '호스트 URL 또는 페어링 링크' : 'Host URL or Pairing Link';
  String get hostUrlHint => isKo
      ? 'https://my-mac.ts.net 또는 jeobts:// · #pair= 붙여넣기'
      : 'https://my-mac.ts.net or paste jeobts:// / #pair=';
  String get pairCodeLabel => isKo ? '페어링 코드 (10자리)' : 'Pairing code (10 chars)';
  String get pairCodeHint => 'ABCDE-FGHIJ';
  String get deviceLabelField => isKo ? '기기 이름 (선택)' : 'Device label (optional)';
  String get deviceLabelHint => isKo ? '내 아이폰 / 맥북' : 'My iPhone / MacBook';
  String get pairSubmit => isKo ? '페어링하고 시작' : 'Pair & Connect';
  String get pairHelp => isKo
      ? '컴퓨터의 JeoBts → 모바일 연결에서 발급한 5분 1회용 코드나 jeobts://pair?... 링크를 붙여넣으세요.'
      : 'Paste the 5-minute single-use code or jeobts://pair?... link from your desktop JeoBts host.';
  String get localUrlLabel => isKo ? '로컬 서버 주소' : 'Local server URL';
  String get localTokenLabel => isKo ? '액세스 토큰' : 'Access token';
  String get localTokenHint =>
      isKo ? 'jbs ui 실행 시 출력되는 토큰 입력' : 'Token printed by jbs ui';
  String get localSubmit => isKo ? '로컬 서버 연결' : 'Connect Local Host';
  String get localNote => isKo
      ? '액세스 토큰은 기기 저장소에 영구 저장되지 않습니다.'
      : 'Your access token is never persisted in local storage.';
  String get demoTitle => isKo ? '오프라인 데모 워크스페이스' : 'Offline Demo Workspace';
  String get demoDescription => isKo
      ? '8명의 기본 봇(제오, 누비, 달칵, 꼼, 톡, 재깍, 메모, 픽셀), 팀 협업, 승인 카드, 컨트롤 플레인을 서버 없이 바로 체험합니다.'
      : 'Try all 8 starter bots, multi-bot team runs, confirmation cards, and the control plane without running a server.';
  String get demoSubmit => isKo ? '데모로 시작하기' : 'Open Demo Workspace';
  String get errCleartextRemote => isKo
      ? '공개 서버는 반드시 https:// 주소여야 합니다. (루프백·사설 LAN·Tailscale만 http:// 허용)'
      : 'Public hosts must use https:// (http:// is allowed only for loopback, private LAN, or Tailscale).';
  String get errInvalidUrl =>
      isKo ? '올바른 서버 URL을 입력하세요.' : 'Enter a valid server URL.';
  String get errMissingCode =>
      isKo ? '페어링 코드를 입력하세요.' : 'Enter a pairing code.';
  String get errMissingToken =>
      isKo ? '액세스 토큰을 입력하세요.' : 'Enter an access token.';

  // Activity screen
  String get waitsForYou => isKo ? '내 확인을 기다리는 작업' : 'Waits for you';
  String get searchTasks => isKo ? '작업 검색...' : 'Search tasks...';
  String get noTasks => isKo ? '표시할 작업이 없습니다.' : 'No tasks to show.';
  String get filterWorking => isKo ? '작업 중' : 'Working';
  String get filterQueued => isKo ? '대기' : 'Queued';
  String get filterDone => isKo ? '완료' : 'Done';
  String get filterFailed => isKo ? '실패' : 'Failed';
  String get filterCancelled => isKo ? '중지됨' : 'Stopped';
  String get filterTeamWork => isKo ? '팀 작업' : 'Team';
  String get taskDetailsTitle => isKo ? '작업 상세' : 'Task Details';
  String get taskPromptLabel => isKo ? '요청 내용' : 'Prompt';
  String get taskOutputLabel => isKo ? '응답' : 'Output';
  String get taskErrorLabel => isKo ? '오류' : 'Error';
  String get taskMetaLabel => isKo ? '실행 정보' : 'Metadata';
  String get taskTeamParts => isKo ? '팀 분담 내역' : 'Team breakdown';
  String get durationLabel => isKo ? '소요 시간' : 'Duration';

  // Team & Control Plane
  String get tabTeamOverview => isKo ? '팀' : 'Team';
  String get tabControlPlane => isKo ? '컨트롤 플레인' : 'Control Plane';
  String get teamEnabled => isKo ? '팀 협업 활성화됨' : 'Team enabled';
  String get teamDisabled => isKo ? '팀 협업 꺼짐' : 'Team disabled';
  String get teamHostPrefix => isKo ? '호스트' : 'Host';
  String get rosterTitle => isKo ? '봇 로스터' : 'Bot Roster';
  String get routePreviewTitle => isKo ? '라우팅 미리보기' : 'Route Preview';
  String get routePreviewHint => isKo
      ? '요청을 입력하면 제오가 어떤 봇을 고를지 미리 보여줍니다.'
      : 'Type a request to preview which bot(s) Jeo would pick.';
  String get previewBtn => isKo ? '미리보기' : 'Preview';
  String get jevTitle => isKo ? 'JEV 의사결정 모드' : 'JEV Decision Mode';
  String get jevOff => isKo ? '끄기' : 'Off';
  String get jevWatch => isKo ? '관찰' : 'Watch';
  String get jevAssist => isKo ? '보조' : 'Assist';
  String get jevStrict => isKo ? '엄격' : 'Strict';
  String get jevOwnerNote => isKo
      ? 'JEV 모드 변경은 로컬 소유자 세션(또는 데모)에서만 가능합니다.'
      : 'Changing JEV mode requires a local owner session (or Demo Mode).';
  String get jevDecisionsLabel => isKo ? '판단 횟수' : 'Decisions';
  String get rtkSavingsLabel => isKo ? 'RTK 절감률' : 'RTK Savings';
  String get skillsTitle => isKo ? '스킬 승인 (HITL)' : 'Skills HITL';
  String get skillsPendingLabel => isKo ? '승인 대기' : 'Pending';
  String get skillsQuarantinedLabel => isKo ? '격리됨' : 'Quarantined';
  String get noPendingSkills =>
      isKo ? '승인 대기 중인 스킬이 없습니다.' : 'No skills waiting for approval.';
  String get ontologyTitle => isKo ? '메모리 · 온톨로지 (kg.db)' : 'Memory & Ontology (kg.db)';
  String get entitiesLabel => isKo ? '엔티티' : 'Entities';
  String get edgesLabel => isKo ? '관계' : 'Edges';
  String get driftLabel => isKo ? '드리프트' : 'Drift';
  String get cuaTitle => isKo ? '화면 제어 안전 게이트 (CUA)' : 'Screen Control Gate (CUA)';
  String get cuaDisabledBadge => isKo ? '안전상 꺼짐' : 'Gated Off';
  String get cuaDenialsLabel => isKo ? '차단 건수' : 'Denials';
  String get cuaDescription => isKo
      ? '이 버전에는 화면 조작 드라이버가 포함되어 있지 않으며, 모든 요청은 정책 게이트에서 차단됩니다.'
      : 'No OS GUI driver is shipped in this build; all requests fail closed at the policy gate.';

  // Settings
  String get aiAccountsTitle => isKo ? '연결된 AI 계정' : 'Connected AI Accounts';
  String get aiAccountsSubtitle => isKo
      ? '키 원문은 앱에 저장되거나 표시되지 않습니다.'
      : 'Raw keys are never stored or shown in the app.';
  String get providerReady => isKo ? '연결됨' : 'Ready';
  String get providerNotReady => isKo ? '미연결' : 'Not ready';
  String get providerDefault => isKo ? '기본' : 'Default';
  String get appearanceTitle => isKo ? '화면 및 언어' : 'Appearance & Language';
  String get themeLabel => isKo ? '테마' : 'Theme';
  String get themeLight => isKo ? '라이트' : 'Light';
  String get themeDark => isKo ? '다크' : 'Dark';
  String get themeSystem => isKo ? '시스템' : 'Auto';
  String get densityLabel => isKo ? '레이아웃 밀도' : 'Layout density';
  String get densityRoomy => isKo ? '여유롭게' : 'Roomy';
  String get densityCompact => isKo ? '촘촘하게' : 'Compact';
  String get displayModeLabel =>
      isKo ? '화면 모드 및 모바일 해상도' : 'Display & Mobile Resolution';
  String get viewportAuto => isKo ? '자동' : 'Auto';
  String get viewportMobile => isKo ? '모바일' : 'Mobile';
  String get viewportDesktop => isKo ? '데스크톱' : 'Desktop';
  String get mobilePresetLabel => isKo ? '모바일 해상도 프리셋' : 'Mobile resolution preset';
  String get mobileLinkedLabel => isKo ? '모바일 연결 뷰' : 'Mobile Linked';
  String get fullDesktopBtn => isKo ? '전체 데스크톱' : 'Full Desktop';
  String get mobileViewTooltip => isKo ? '모바일 해상도로 보기' : 'Switch to Mobile View';
  String get savedHostsTitle => isKo ? '저장된 데스크톱 호스트' : 'Saved Desktop Hosts';
  String get hostOsLabel => isKo ? '호스트 OS' : 'Host OS';
  String get removeHostTooltip => isKo ? '저장된 호스트 삭제' : 'Remove saved host';
  String get mobileLinkTitle =>
      isKo ? '모바일 ↔ macOS/Windows 연결' : 'Mobile ↔ macOS/Windows Link';
  String get mobileLinkSubtitle => isKo
      ? 'QR 코드 또는 jeobts:// 딥링크로 휴대폰과 데스크톱을 안전하게 페어링합니다.'
      : 'Pair a phone with your desktop host using a QR code or jeobts:// deep link.';
  String get generatePairQr => isKo ? 'QR 페어링 코드 발급' : 'Generate Pair QR';
  String get rotatePairQr => isKo ? '코드 새로 발급' : 'Rotate Code';
  String get copyJeobtsUri => isKo ? 'jeobts:// 복사' : 'Copy jeobts://';
  String get copyPairUrl => isKo ? '웹 링크 복사' : 'Copy URL';
  String get copyPairCode => isKo ? '코드 복사' : 'Copy Code';
  String expiresInMinutes(int mins) =>
      isKo ? '약 $mins분 후 만료 (1회용)' : 'Expires in ~$mins min (single-use)';
  String get pairedDevicesTitle => isKo ? '페어링된 기기' : 'Paired Devices';
  String get noPairedDevices =>
      isKo ? '연결된 모바일 기기가 없습니다.' : 'No paired devices yet.';
  String get currentDeviceBadge => isKo ? '현재 기기' : 'Current';
  String get revokeDevice => isKo ? '연결 해제' : 'Revoke';
  String get demoQrHint => isKo
      ? '데모 미리보기용 샘플 QR입니다. 실제 연결은 로컬/HTTPS 호스트에서 발급하세요.'
      : 'Sample QR for offline Demo preview. Generate on a live host for real pairing.';
  String get localOnlyNote => isKo
      ? '새 코드 발급은 로컬 소유자 세션에서 가능합니다.'
      : 'Generating codes requires a local owner session.';
  String get languageLabel => isKo ? '언어' : 'Language';
  String get aboutTitle => isKo ? '정보 및 보안' : 'About & Safety';
  String get versionLabel => isKo ? '버전' : 'Version';
  String get platformLabel => isKo ? '플랫폼' : 'Platform';
  String get safetyStatement => isKo
      ? 'JeoBts는 내 컴퓨터(~/.jeobts)에 모든 데이터를 보관하는 로컬 우선 AI 봇 오케스트레이터입니다. 새 봇은 읽기 전용으로 시작하며, 파일 변경 전에는 항상 승인을 요청합니다.'
      : 'JeoBts is a local-first AI bot orchestrator that keeps data on your computer (~/.jeobts). New bots start read-only and ask before editing files.';

  // Access labels
  String accessLabel(String access) {
    switch (access) {
      case 'worktree-write':
      case 'write':
        return isKo ? '파일 변경 가능' : 'Can edit files';
      case 'full':
        return isKo ? '전체 권한' : 'Full access';
      default:
        return isKo ? '읽기 전용' : 'Read-only';
    }
  }

  String taskStateLabel(String state) {
    switch (state) {
      case 'needs_confirm':
        return isKo ? '승인 대기' : 'Needs OK';
      case 'running':
        return isKo ? '작업 중' : 'Working';
      case 'queued':
        return isKo ? '대기 중' : 'Queued';
      case 'done':
        return isKo ? '완료' : 'Done';
      case 'failed':
        return isKo ? '실패' : 'Failed';
      case 'cancelled':
        return isKo ? '중지됨' : 'Stopped';
      default:
        return state;
    }
  }

  String thinkingLevelLabel(String level) {
    switch (level) {
      case 'off':
        return isKo ? '끄기' : 'Off';
      case 'low':
        return isKo ? '짧게' : 'Low';
      case 'medium':
        return isKo ? '보통' : 'Medium';
      case 'high':
        return isKo ? '길게' : 'High';
      case 'max':
      case 'xhigh':
        return isKo ? '가장 길게' : 'Longest';
      default:
        return level;
    }
  }

  String jevModeLabel(String mode) {
    switch (mode) {
      case 'shadow':
      case 'watch':
        return jevWatch;
      case 'advisory':
      case 'assist':
        return jevAssist;
      case 'enforce':
      case 'strict':
        return jevStrict;
      default:
        return jevOff;
    }
  }

  String closeLabel() => isKo ? '닫기' : 'Close';
}
