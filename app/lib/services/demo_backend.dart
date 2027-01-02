import '../models/models.dart';

/// Offline in-memory JeoBts workspace preloaded with all 8 starter bots, a
/// multi-bot room, a Slack channel, a live HITL confirmation card, a team run,
/// and control-plane metrics.
class DemoBackend {
  DemoBackend({AppLang initialLang = AppLang.ko}) : _lang = initialLang {
    _seed();
  }

  AppLang _lang;
  int _nextTaskId = 109;

  late List<BotInfo> _bots;
  late List<RoomInfo> _rooms;
  late List<ChannelInfo> _channels;
  late List<TaskItem> _tasks;
  late TeamSnapshot _team;
  late EvolveOverview _evolve;
  late List<ProviderStatus> _providers;

  AppLang get lang => _lang;

  void setLang(AppLang lang) {
    if (_lang == lang) return;
    _lang = lang;
    _bots = _bots
        .map((b) => b.copyWith(description: _botDescription(b.slug, _lang)))
        .toList(growable: true);
    _syncWaitingCounts();
  }

  List<BotInfo> get bots => List<BotInfo>.unmodifiable(_bots);
  List<RoomInfo> get rooms => List<RoomInfo>.unmodifiable(_rooms);
  List<ChannelInfo> get channels => List<ChannelInfo>.unmodifiable(_channels);
  List<TaskItem> get tasks => List<TaskItem>.unmodifiable(_tasks);
  TeamSnapshot get team => _team;
  EvolveOverview get evolve => _evolve;
  List<ProviderStatus> get providers =>
      List<ProviderStatus>.unmodifiable(_providers);

  void reset() {
    _nextTaskId = 109;
    _seed();
  }

  /// Sends a prompt synchronously into the offline demo workspace.
  TaskItem sendMessage({
    required String botSlug,
    required String prompt,
    String? sessionId,
    String model = 'auto',
    String thinking = 'medium',
    bool dryRun = false,
    bool requireConfirm = false,
    bool codingFiles = false,
    String codingWorkspace = '',
    AppLang? lang,
  }) {
    final activeLang = lang ?? _lang;
    final trimmed = prompt.trim();
    final effectiveModel = model.isEmpty || model == 'auto'
        ? 'claude-sonnet-4'
        : model;
    final now = DateTime.now().toUtc().toIso8601String();
    final id = _nextTaskId++;
    final bot = _bots.firstWhere(
      (b) => b.slug == botSlug,
      orElse: () => _bots.first,
    );

    final isChannel = sessionId != null && sessionId.startsWith('channel:');
    final isRoom = sessionId != null && sessionId.startsWith('room:');

    TaskItem task;
    if (requireConfirm || codingFiles) {
      final folder = codingWorkspace.trim().isNotEmpty
          ? codingWorkspace.trim()
          : (bot.workspace.isNotEmpty ? bot.workspace : '~/orca/jeo-bot');
      final question = activeLang == AppLang.ko
          ? '${bot.displayName(activeLang)}가 "$folder" 폴더에서 다음 작업을 실행하려 합니다:\n$trimmed\n진행할까요?'
          : '${bot.displayName(activeLang)} wants to run this action in "$folder":\n$trimmed\nProceed?';
      task = TaskItem(
        id: id,
        botSlug: bot.slug,
        sessionId: sessionId,
        prompt: trimmed,
        state: 'needs_confirm',
        model: effectiveModel,
        thinking: thinking,
        dryRun: dryRun,
        createdAt: now,
        confirmCard: ConfirmCard(
          kind: codingFiles ? 'code_edit' : 'confirm',
          botSlug: bot.slug,
          agent: 'claude',
          model: effectiveModel,
          folder: folder,
          question: question,
          hasExternalText: isChannel,
        ),
      );
    } else if (!isRoom &&
        bot.slug == 'jeo' &&
        _looksLikeTeamRequest(trimmed)) {
      final parts = _buildDemoTeamParts(trimmed, activeLang);
      task = TaskItem(
        id: id,
        botSlug: 'jeo',
        sessionId: sessionId,
        prompt: trimmed,
        output: _buildTeamSummaryOutput(parts, activeLang, dryRun: dryRun),
        state: 'done',
        model: effectiveModel,
        thinking: thinking,
        dryRun: dryRun,
        durationMs: 1420,
        createdAt: now,
        teamParts: parts,
      );
      _team = _team.copyWith(
        recentRuns: [task, ..._team.recentRuns],
      );
    } else {
      final reply = _buildBotReply(
        bot: bot,
        prompt: trimmed,
        lang: activeLang,
        dryRun: dryRun,
        isRoom: isRoom,
        isChannel: isChannel,
      );
      task = TaskItem(
        id: id,
        botSlug: bot.slug,
        sessionId: sessionId,
        prompt: trimmed,
        output: reply,
        state: 'done',
        model: effectiveModel,
        thinking: thinking,
        dryRun: dryRun,
        durationMs: 520,
        createdAt: now,
      );
    }

    _tasks = [..._tasks, task];
    if (isRoom) {
      final roomId = sessionId.substring('room:'.length);
      _rooms = _rooms.map((r) {
        if (r.id != roomId) return r;
        return RoomInfo(
          id: r.id,
          name: r.name,
          members: r.members,
          lastMessage: task.output.isNotEmpty ? task.output : task.prompt,
          lastSender: bot.slug,
          updatedAt: now,
        );
      }).toList(growable: true);
    }
    _syncWaitingCounts();
    return task;
  }

  /// Resolves a `needs_confirm` task (`0` = Go ahead, `1` = Dry run, `2` = Cancel).
  TaskItem? confirmTask(
    int taskId,
    int choiceIndex, {
    AppLang? lang,
  }) {
    final activeLang = lang ?? _lang;
    final idx = _tasks.indexWhere((t) => t.id == taskId);
    if (idx < 0) return null;
    final current = _tasks[idx];
    if (!current.isWaiting) return current;

    final folder = current.confirmCard?.folder.isNotEmpty == true
        ? current.confirmCard!.folder
        : '~/orca/jeo-bot';

    TaskItem updated;
    if (choiceIndex == 0) {
      updated = current.copyWith(
        state: 'done',
        dryRun: false,
        durationMs: 1180,
        output: activeLang == AppLang.ko
            ? '승인되어 "$folder"에서 작업을 완료했습니다. (데모 시뮬레이션: 실제 디스크 파일은 변경되지 않았습니다.)'
            : 'Approved and completed in "$folder". (Demo simulation: no local files were modified.)',
        clearConfirmCard: true,
      );
    } else if (choiceIndex == 1) {
      updated = current.copyWith(
        state: 'done',
        dryRun: true,
        durationMs: 640,
        output: activeLang == AppLang.ko
            ? '테스트 전용(dry-run)으로 검증했습니다. "$folder"의 파일은 변경되지 않았습니다.'
            : 'Ran in test-only (dry-run) mode. No files in "$folder" were changed.',
        clearConfirmCard: true,
      );
    } else {
      updated = current.copyWith(
        state: 'cancelled',
        durationMs: 0,
        output: activeLang == AppLang.ko
            ? '요청이 취소되어 아무 작업도 실행하지 않았습니다.'
            : 'Cancelled. Nothing was executed.',
        clearConfirmCard: true,
      );
    }

    _tasks = [
      for (var i = 0; i < _tasks.length; i++) i == idx ? updated : _tasks[i],
    ];
    _syncWaitingCounts();
    return updated;
  }

  /// Stops a running, queued, or waiting task in Demo Mode.
  TaskItem? cancelTask(int taskId, {AppLang? lang}) {
    final activeLang = lang ?? _lang;
    final idx = _tasks.indexWhere((t) => t.id == taskId);
    if (idx < 0) return null;
    final current = _tasks[idx];
    if (current.isTerminal) return current;

    final updated = current.copyWith(
      state: 'cancelled',
      output: activeLang == AppLang.ko
          ? '사용자에 의해 작업이 중지되었습니다.'
          : 'Stopped by user.',
      clearConfirmCard: true,
    );
    _tasks = [
      for (var i = 0; i < _tasks.length; i++) i == idx ? updated : _tasks[i],
    ];
    _syncWaitingCounts();
    return updated;
  }

  /// Computes a deterministic routing preview for the Team tab.
  RoutePreviewResult previewRoute(String text, {AppLang? lang}) {
    final activeLang = lang ?? _lang;
    final trimmed = text.trim();
    final lower = trimmed.toLowerCase();
    final isKo = activeLang == AppLang.ko;

    if (trimmed.isEmpty) {
      return RoutePreviewResult(
        chosenBot: 'jeo',
        mode: 'direct',
        reason: isKo ? '입력이 비어 있어 호스트 제오가 대기합니다.' : 'Empty request defaults to host Jeo.',
      );
    }

    final mentioned = _bots
        .where(
          (b) =>
              lower.contains('@${b.slug}') ||
              (b.koreanName.isNotEmpty && trimmed.contains('@${b.koreanName}')),
        )
        .map((b) => b.slug)
        .toList(growable: false);

    if (mentioned.length > 1 || _looksLikeTeamRequest(trimmed)) {
      final chosen = mentioned.length > 1 ? mentioned : const ['nubi', 'jaekkak', 'tok'];
      return RoutePreviewResult(
        chosenBot: 'jeo',
        mode: 'team',
        reason: isKo
            ? '여러 전문 영역이 포함되어 제오가 팀 작업으로 분배합니다.'
            : 'Multiple specialties detected; Jeo coordinates a team run.',
        subtasks: [
          for (final slug in chosen)
            '$slug: ${_routeSubtaskLabel(slug, isKo)}',
        ],
      );
    }

    if (mentioned.length == 1) {
      final slug = mentioned.first;
      return RoutePreviewResult(
        chosenBot: slug,
        mode: 'direct',
        reason: isKo
            ? '@멘션으로 지정된 $slug에게 바로 전달합니다.'
            : 'Explicitly @mentioned; routed directly to $slug.',
      );
    }

    if (_containsAny(lower, const ['code', 'edit', 'fix', 'rust', 'patch', '파일', '코드', '수정', '버그'])) {
      return RoutePreviewResult(
        chosenBot: 'dalkak',
        mode: 'delegate',
        reason: isKo
            ? '코드·파일 수정 요청으로 달칵(워크트리 쓰기)에 위임하며 실행 전 승인을 받습니다.'
            : 'Code/file edit request; delegated to Dalkak (worktree-write) with confirmation.',
      );
    }
    if (_containsAny(lower, const ['review', 'security', 'audit', 'cve', '리뷰', '보안', '점검'])) {
      return RoutePreviewResult(
        chosenBot: 'kkom',
        mode: 'delegate',
        reason: isKo
            ? '코드·보안 검토 성격이므로 꼼(읽기 전용)에게 맡깁니다.'
            : 'Security/review request; delegated to Kkom (read-only).',
      );
    }
    if (_containsAny(lower, const ['search', 'research', 'docs', 'web', '검색', '조사', '문서'])) {
      return RoutePreviewResult(
        chosenBot: 'nubi',
        mode: 'delegate',
        reason: isKo
            ? '자료 조사 요청이므로 누비에게 위임합니다.'
            : 'Research request; delegated to Nubi.',
      );
    }
    if (_containsAny(lower, const ['design', 'ui', 'ux', 'mockup', 'icon', '디자인', '화면', '시안'])) {
      return RoutePreviewResult(
        chosenBot: 'pixel',
        mode: 'delegate',
        reason: isKo
            ? 'UI/디자인 초안 요청이므로 픽셀에게 위임합니다.'
            : 'UI/design request; delegated to Pixel.',
      );
    }
    if (_containsAny(lower, const ['slack', 'discord', 'message', 'post', 'announce', '알림', '공지', '슬랙'])) {
      return RoutePreviewResult(
        chosenBot: 'tok',
        mode: 'delegate',
        reason: isKo
            ? '채널 소통·공지 작성 요청이므로 톡에게 위임합니다.'
            : 'Messaging/channel request; delegated to Tok.',
      );
    }
    if (_containsAny(lower, const ['schedule', 'remind', 'deadline', 'summary', '일정', '요약', '마감'])) {
      return RoutePreviewResult(
        chosenBot: 'jaekkak',
        mode: 'delegate',
        reason: isKo
            ? '일정·핵심 요약 요청이므로 재깍에게 위임합니다.'
            : 'Schedule/summary request; delegated to Jaekkak.',
      );
    }
    if (_containsAny(lower, const ['note', 'memory', 'kg', 'ontology', '메모', '기억', '정리'])) {
      return RoutePreviewResult(
        chosenBot: 'memo',
        mode: 'delegate',
        reason: isKo
            ? '메모·지식 그래프 정리 요청이므로 메모에게 위임합니다.'
            : 'Note/memory request; delegated to Memo.',
      );
    }

    return RoutePreviewResult(
      chosenBot: 'jeo',
      mode: 'direct',
      reason: isKo
          ? '일반 대화이므로 호스트 제오가 직접 응답합니다.'
          : 'General request; handled directly by host Jeo.',
    );
  }

  /// Updates JEV mode in Demo Mode.
  void setJevMode(String mode) {
    final normalized = _normalizeJevMode(mode);
    _evolve = _evolve.copyWith(jevMode: normalized);
    _team = _team.copyWith(jevMode: normalized);
  }

  void _seed() {
    _bots = [
      BotInfo(
        slug: 'jeo',
        name: 'Jeo',
        koreanName: '제오',
        description: _botDescription('jeo', _lang),
        avatar: 'jeo',
        access: 'readonly',
        model: 'auto',
        thinking: 'medium',
        isHost: true,
      ),
      BotInfo(
        slug: 'nubi',
        name: 'Nubi',
        koreanName: '누비',
        description: _botDescription('nubi', _lang),
        avatar: 'nubi',
        access: 'readonly',
        model: 'auto',
        thinking: 'medium',
      ),
      BotInfo(
        slug: 'dalkak',
        name: 'Dalkak',
        koreanName: '달칵',
        description: _botDescription('dalkak', _lang),
        avatar: 'dalkak',
        access: 'worktree-write',
        model: 'claude-sonnet-4',
        thinking: 'high',
        workspace: '~/orca/jeo-bot',
        waitingCount: 1,
      ),
      BotInfo(
        slug: 'kkom',
        name: 'Kkom',
        koreanName: '꼼',
        description: _botDescription('kkom', _lang),
        avatar: 'kkom',
        access: 'readonly',
        model: 'auto',
        thinking: 'high',
      ),
      BotInfo(
        slug: 'tok',
        name: 'Tok',
        koreanName: '톡',
        description: _botDescription('tok', _lang),
        avatar: 'tok',
        access: 'readonly',
        model: 'auto',
        thinking: 'low',
      ),
      BotInfo(
        slug: 'jaekkak',
        name: 'Jaekkak',
        koreanName: '재깍',
        description: _botDescription('jaekkak', _lang),
        avatar: 'jaekkak',
        access: 'readonly',
        model: 'auto',
        thinking: 'low',
      ),
      BotInfo(
        slug: 'memo',
        name: 'Memo',
        koreanName: '메모',
        description: _botDescription('memo', _lang),
        avatar: 'memo',
        access: 'readonly',
        model: 'auto',
        thinking: 'medium',
      ),
      BotInfo(
        slug: 'pixel',
        name: 'Pixel',
        koreanName: '픽셀',
        description: _botDescription('pixel', _lang),
        avatar: 'pixel',
        access: 'readonly',
        model: 'auto',
        thinking: 'medium',
      ),
    ];

    _rooms = const [
      RoomInfo(
        id: 'room-launch',
        name: 'Product Launch Crew',
        members: ['jeo', 'nubi', 'pixel', 'tok'],
        lastMessage:
            'Release banner draft & Korean/English changelog checklist are ready for review.',
        lastSender: 'pixel',
        updatedAt: '2026-12-31T08:40:00Z',
      ),
    ];

    _channels = const [
      ChannelInfo(
        name: 'eng-updates',
        kind: 'slack',
        botSlug: 'tok',
        listening: true,
        connected: true,
      ),
    ];

    final teamRun = TaskItem(
      id: 103,
      botSlug: 'jeo',
      prompt: '출시 공지 초안을 준비하고 핵심 변경사항과 일정을 정리해줘 / Prepare the launch briefing',
      output:
          '3 bots finished their parts:\n'
          '• Nubi gathered competitor release notes and key user questions.\n'
          '• Jaekkak mapped the 3-day rollout checklist and verification milestones.\n'
          '• Tok drafted a concise announcement for #eng-updates.',
      state: 'done',
      model: 'claude-sonnet-4',
      thinking: 'medium',
      durationMs: 2140,
      createdAt: '2026-12-31T08:15:00Z',
      teamParts: const [
        TeamPart(
          botSlug: 'nubi',
          summary: 'Research highlights & release note benchmarks',
          state: 'done',
          output: 'Collected 5 comparable local-first tool launch announcements and top FAQ items.',
        ),
        TeamPart(
          botSlug: 'jaekkak',
          summary: 'Rollout timeline & verification checklist',
          state: 'done',
          output: 'Day 1: QA + parity check • Day 2: Tailscale pairing check • Day 3: Public release.',
        ),
        TeamPart(
          botSlug: 'tok',
          summary: 'Slack announcement draft for #eng-updates',
          state: 'done',
          output: 'Drafted a bilingual summary highlighting read-only defaults and HITL edit confirmations.',
        ),
      ],
    );

    final confirmTask = TaskItem(
      id: 108,
      botSlug: 'dalkak',
      prompt: 'Update crates/jeo-bot-orch/src/ui.rs to tighten empty SSE frame handling.',
      state: 'needs_confirm',
      model: 'claude-sonnet-4',
      thinking: 'high',
      createdAt: '2026-12-31T09:05:00Z',
      confirmCard: const ConfirmCard(
        kind: 'code_edit',
        botSlug: 'dalkak',
        agent: 'claude',
        model: 'claude-sonnet-4',
        folder: '~/orca/jeo-bot',
        question:
            'Edit crates/jeo-bot-orch/src/ui.rs to skip redundant keep-alive frames when no client listeners are active? / crates/jeo-bot-orch/src/ui.rs 파일을 수정할까요?',
        hasExternalText: false,
      ),
    );

    _tasks = [
      const TaskItem(
        id: 101,
        botSlug: 'nubi',
        prompt: 'Tailscale Serve HTTPS 설정 주의사항을 간단히 정리해줘.',
        output:
            '1) tailscale serve --bg http://127.0.0.1:4789로 루프백만 공개하세요.\n'
            '2) 원격 기기는 5분 1회용 페어링 코드(#pair=)로 연결합니다.\n'
            '3) 소유자 액세스 토큰은 기기 저장소에 남기지 않는 것이 안전합니다.',
        state: 'done',
        model: 'claude-sonnet-4',
        thinking: 'medium',
        durationMs: 780,
        createdAt: '2026-12-31T07:50:00Z',
      ),
      const TaskItem(
        id: 102,
        botSlug: 'tok',
        prompt: 'Draft a short standup update for #eng-updates.',
        output:
            'Good morning team! Today we are finalizing the Flutter client demo workspace, verifying Rattle policy parity, and testing mobile pairing over Tailscale HTTPS.',
        state: 'done',
        model: 'gpt-5-codex',
        thinking: 'low',
        durationMs: 410,
        createdAt: '2026-12-31T08:05:00Z',
      ),
      teamRun,
      const TaskItem(
        id: 104,
        botSlug: 'pixel',
        sessionId: 'room:room-launch',
        prompt: 'Let us align on the launch card layout and status badges.',
        output:
            'Kept the palette calm: neutral surfaces, single blue accent, and warm amber exclusively for HITL confirmations.',
        state: 'done',
        model: 'claude-sonnet-4',
        thinking: 'medium',
        durationMs: 630,
        createdAt: '2026-12-31T08:38:00Z',
      ),
      const TaskItem(
        id: 105,
        botSlug: 'tok',
        sessionId: 'channel:eng-updates',
        prompt: '[#eng-updates] Any blockers for the 0.0.5 build?',
        output:
            'No blockers reported. Waiting on one confirmation card from Dalkak before running the final check suite.',
        state: 'done',
        model: 'claude-sonnet-4',
        thinking: 'low',
        durationMs: 390,
        createdAt: '2026-12-31T08:52:00Z',
      ),
      confirmTask,
    ];

    _team = TeamSnapshot(
      enabled: true,
      hostSlug: 'jeo',
      jevMode: 'advisory',
      members: _bots.map((b) => b.slug).toList(growable: false),
      recentRuns: [teamRun],
    );

    _evolve = const EvolveOverview(
      jevMode: 'advisory',
      jevDecisions: 47,
      rtkSavingsPct: 68.4,
      skillsPending: 1,
      skillsQuarantined: 0,
      ontologyEntities: 142,
      ontologyEdges: 318,
      ontologyDriftRatio: 0.04,
      kgSizeBytes: 18 * 1024 * 1024,
      kgCapBytes: 256 * 1024 * 1024,
      cuaEnabled: false,
      cuaDenials: 3,
      pendingSkills: [
        PendingSkill(
          botSlug: 'dalkak',
          name: 'rust-clippy-fix',
          sha256: '9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08',
          summary:
              'Runs clippy checks in an isolated worktree and proposes minimal lint fixes.',
          status: 'needs_confirm',
        ),
      ],
    );

    _providers = const [
      ProviderStatus(
        id: 'claude',
        name: 'Claude',
        kind: 'oauth',
        ready: true,
        isDefault: true,
        defaultModel: 'claude-sonnet-4',
      ),
      ProviderStatus(
        id: 'codex',
        name: 'Codex',
        kind: 'oauth',
        ready: true,
        defaultModel: 'gpt-5-codex',
      ),
      ProviderStatus(
        id: 'agy',
        name: 'Antigravity',
        kind: 'oauth',
        ready: false,
        defaultModel: 'gemini-2.5-pro',
      ),
      ProviderStatus(
        id: 'ollama',
        name: 'Ollama',
        kind: 'local',
        ready: true,
        defaultModel: 'qwen3:8b',
      ),
    ];

    _syncWaitingCounts();
  }

  void _syncWaitingCounts() {
    final counts = <String, int>{};
    for (final task in _tasks) {
      if (task.isWaiting) {
        counts[task.botSlug] = (counts[task.botSlug] ?? 0) + 1;
      }
    }
    _bots = _bots
        .map((b) => b.copyWith(waitingCount: counts[b.slug] ?? 0))
        .toList(growable: true);
  }

  static String _botDescription(String slug, AppLang lang) {
    final isKo = lang == AppLang.ko;
    switch (slug) {
      case 'jeo':
        return isKo
            ? '팀 리더 호스트 · 요청을 알맞은 봇에게 나누고 결과를 정리합니다.'
            : 'Host & team lead · routes requests across bots and summarizes results.';
      case 'nubi':
        return isKo
            ? '리서치 전문 · 문서와 웹 자료를 빠르게 탐색해 요약합니다.'
            : 'Research specialist · explores docs and references with concise briefs.';
      case 'dalkak':
        return isKo
            ? '코딩 담당 · 워크트리에서 파일을 수정하며 항상 승인을 먼저 요청합니다.'
            : 'Coding builder · edits files in a worktree and always asks before acting.';
      case 'kkom':
        return isKo
            ? '리뷰·보안 점검 · 변경사항과 정책 규칙을 꼼꼼히 살핍니다.'
            : 'Review & security · audits diffs and policy boundaries (read-only).';
      case 'tok':
        return isKo
            ? '소통·채널 연동 · Slack/Discord 공지와 상태 업데이트를 작성합니다.'
            : 'Messaging & channels · drafts updates for Slack and Discord threads.';
      case 'jaekkak':
        return isKo
            ? '일정·요약 도우미 · 체크리스트와 마일스톤을 재깍 정리합니다.'
            : 'Schedules & quick digests · turns notes into crisp checklists.';
      case 'memo':
        return isKo
            ? '메모·지식 그래프 · 중요한 결정과 맥락을 오래 기억합니다.'
            : 'Notes & knowledge graph · captures decisions and project memory.';
      case 'pixel':
        return isKo
            ? 'UI·디자인 감각 · 화면 구조, 카피, 시각적 균형을 제안합니다.'
            : 'UI & visual drafts · refines layouts, badges, and microcopy.';
      default:
        return '';
    }
  }

  static bool _looksLikeTeamRequest(String text) {
    final lower = text.toLowerCase();
    return _containsAny(lower, const [
      'team',
      'launch',
      'release',
      'briefing',
      'plan',
      'together',
      '팀',
      '출시',
      '같이',
      '함께',
      '기획',
      '분배',
    ]);
  }

  static List<TeamPart> _buildDemoTeamParts(String prompt, AppLang lang) {
    final isKo = lang == AppLang.ko;
    return [
      TeamPart(
        botSlug: 'nubi',
        summary: isKo ? '핵심 자료 조사' : 'Gather key context',
        state: 'done',
        output: isKo
            ? '"$prompt"와 관련된 주요 체크포인트를 정리했습니다.'
            : 'Summarized relevant background for "$prompt".',
      ),
      TeamPart(
        botSlug: 'jaekkak',
        summary: isKo ? '실행 체크리스트 작성' : 'Build execution checklist',
        state: 'done',
        output: isKo
            ? '우선순위 3단계와 완료 기준을 정의했습니다.'
            : 'Outlined 3 priority steps with clear completion criteria.',
      ),
      TeamPart(
        botSlug: 'tok',
        summary: isKo ? '공유 메시지 초안' : 'Draft team share note',
        state: 'done',
        output: isKo
            ? '팀 채널에 올릴 한 줄 요약 초안을 준비했습니다.'
            : 'Prepared a concise status blurb for the team channel.',
      ),
    ];
  }

  static String _buildTeamSummaryOutput(
    List<TeamPart> parts,
    AppLang lang, {
    required bool dryRun,
  }) {
    final isKo = lang == AppLang.ko;
    final prefix = dryRun
        ? (isKo ? '[테스트 전용] ' : '[Test only] ')
        : '';
    if (isKo) {
      return '$prefix제오가 ${parts.length}명의 봇과 함께 작업을 마쳤습니다:\n'
          '${parts.map((p) => '• ${p.botSlug}: ${p.summary}').join('\n')}';
    }
    return '${prefix}Jeo coordinated ${parts.length} bots to finish this request:\n'
        '${parts.map((p) => '• ${p.botSlug}: ${p.summary}').join('\n')}';
  }

  static String _buildBotReply({
    required BotInfo bot,
    required String prompt,
    required AppLang lang,
    required bool dryRun,
    required bool isRoom,
    required bool isChannel,
  }) {
    final isKo = lang == AppLang.ko;
    final tag = dryRun ? (isKo ? '[테스트 전용] ' : '[Test only] ') : '';
    final scope = isRoom
        ? (isKo ? '그룹 대화에 공유했습니다. ' : 'Posted in the group room. ')
        : isChannel
            ? (isKo ? '채널 스레드 응답 초안입니다. ' : 'Draft reply for the channel thread. ')
            : '';

    if (isKo) {
      switch (bot.slug) {
        case 'dalkak':
          return '$tag$scope달칵이 읽기 전용으로 요청을 확인했습니다: "$prompt". 파일을 수정하려면 + 메뉴에서 "프로젝트 파일 변경"을 켜 주세요.';
        case 'kkom':
          return '$tag$scope꼼이 검토를 마쳤습니다: "$prompt" — 정책 경계 위반 징후는 없으며, 변경 전 테스트 실행을 권장합니다.';
        case 'nubi':
          return '$tag$scope누비가 핵심 포인트를 모았습니다: "$prompt"와 관련해 참고할 항목 3가지를 정리할 준비가 되었습니다.';
        case 'tok':
          return '$tag$scope톡이 간결한 안내 문구를 다듬었습니다: "$prompt"';
        case 'jaekkak':
          return '$tag$scope재깍! "$prompt" 항목을 1) 확인 2) 실행 3) 공유 3단계 체크리스트로 정리했습니다.';
        case 'memo':
          return '$tag$scope메모에 저장할 데모 요약을 만들었습니다: "$prompt"';
        case 'pixel':
          return '$tag$scope픽셀이 UI 관점으로 정리했습니다: 여백과 대비를 유지하면서 "$prompt" 흐름을 단순화하는 것을 추천합니다.';
        default:
          return '$tag$scope제오입니다. "$prompt" 요청을 확인했습니다. (데모 모드 응답)';
      }
    }

    switch (bot.slug) {
      case 'dalkak':
        return '$tag${scope}Dalkak reviewed "$prompt" in read-only mode. Enable "Change files in a project" in + to trigger an edit confirmation card.';
      case 'kkom':
        return '$tag${scope}Kkom reviewed "$prompt": no policy boundary issues detected. Consider a dry-run before applying edits.';
      case 'nubi':
        return '$tag${scope}Nubi gathered 3 focused reference points for "$prompt" (demo response).';
      case 'tok':
        return '$tag${scope}Tok drafted a concise update for "$prompt".';
      case 'jaekkak':
        return '$tag${scope}Jaekkak turned "$prompt" into a quick 3-step checklist: Review → Run → Share.';
      case 'memo':
        return '$tag${scope}Memo captured a structured demo note for "$prompt".';
      case 'pixel':
        return '$tag${scope}Pixel suggests keeping calm surface contrast and simplifying the "$prompt" interaction flow.';
      default:
        return '$tag${scope}Jeo received "$prompt" and is ready to help (offline demo reply).';
    }
  }

  static String _routeSubtaskLabel(String slug, bool isKo) {
    switch (slug) {
      case 'nubi':
        return isKo ? '배경 자료 조사' : 'Research background';
      case 'dalkak':
        return isKo ? '코드 변경안 준비' : 'Draft code patch';
      case 'kkom':
        return isKo ? '보안·품질 점검' : 'Audit safety & quality';
      case 'tok':
        return isKo ? '채널 공지 작성' : 'Draft channel update';
      case 'jaekkak':
        return isKo ? '일정·체크리스트 정리' : 'Build checklist';
      case 'memo':
        return isKo ? '메모·온톨로지 기록' : 'Record note';
      case 'pixel':
        return isKo ? 'UI 시안 점검' : 'Check UI layout';
      default:
        return isKo ? '조율 및 요약' : 'Coordinate & summarize';
    }
  }

  static String _normalizeJevMode(String mode) {
    switch (mode.trim().toLowerCase()) {
      case 'shadow':
      case 'watch':
        return 'shadow';
      case 'advisory':
      case 'assist':
        return 'advisory';
      case 'enforce':
      case 'strict':
        return 'enforce';
      default:
        return 'off';
    }
  }

  static bool _containsAny(String haystack, List<String> needles) {
    for (final needle in needles) {
      if (haystack.contains(needle)) return true;
    }
    return false;
  }
}
