import 'package:flutter/foundation.dart';

/// How the app is connected to a JeoBts backend.
enum ConnectionMode {
  demo,
  localToken,
  pairedDevice,
}

/// Supported UI languages.
enum AppLang {
  ko,
  en,
}

/// Active connection metadata (never holds raw owner access tokens in prefs).
@immutable
class ConnectionConfig {
  const ConnectionConfig({
    this.baseUrl = 'http://127.0.0.1:4789',
    this.mode = ConnectionMode.demo,
    this.deviceLabel = '',
    this.isOwner = true,
    this.connected = true,
    this.lastError,
  });

  final String baseUrl;
  final ConnectionMode mode;
  final String deviceLabel;
  final bool isOwner;
  final bool connected;
  final String? lastError;

  bool get isDemo => mode == ConnectionMode.demo;
  bool get isPaired => mode == ConnectionMode.pairedDevice;
  bool get isLocal => mode == ConnectionMode.localToken;

  ConnectionConfig copyWith({
    String? baseUrl,
    ConnectionMode? mode,
    String? deviceLabel,
    bool? isOwner,
    bool? connected,
    String? lastError,
    bool clearError = false,
  }) {
    return ConnectionConfig(
      baseUrl: baseUrl ?? this.baseUrl,
      mode: mode ?? this.mode,
      deviceLabel: deviceLabel ?? this.deviceLabel,
      isOwner: isOwner ?? this.isOwner,
      connected: connected ?? this.connected,
      lastError: clearError ? null : (lastError ?? this.lastError),
    );
  }
}

/// Normalized representation of a JeoBts bot.
@immutable
class BotInfo {
  const BotInfo({
    required this.slug,
    required this.name,
    this.koreanName = '',
    this.description = '',
    this.avatar = '',
    this.access = 'readonly',
    this.model = 'auto',
    this.thinking = 'medium',
    this.paused = false,
    this.isHost = false,
    this.workspace = '',
    this.unreadCount = 0,
    this.waitingCount = 0,
  });

  final String slug;
  final String name;
  final String koreanName;
  final String description;
  final String avatar;
  final String access;
  final String model;
  final String thinking;
  final bool paused;
  final bool isHost;
  final String workspace;
  final int unreadCount;
  final int waitingCount;

  String displayName(AppLang lang) =>
      (lang == AppLang.ko && koreanName.isNotEmpty) ? koreanName : name;

  String get avatarId {
    final candidate = avatar.isNotEmpty ? avatar : slug;
    const known = {
      'jeo',
      'nubi',
      'dalkak',
      'kkom',
      'tok',
      'jaekkak',
      'memo',
      'pixel',
    };
    return known.contains(candidate.toLowerCase())
        ? candidate.toLowerCase()
        : '';
  }

  BotInfo copyWith({
    String? slug,
    String? name,
    String? koreanName,
    String? description,
    String? avatar,
    String? access,
    String? model,
    String? thinking,
    bool? paused,
    bool? isHost,
    String? workspace,
    int? unreadCount,
    int? waitingCount,
  }) {
    return BotInfo(
      slug: slug ?? this.slug,
      name: name ?? this.name,
      koreanName: koreanName ?? this.koreanName,
      description: description ?? this.description,
      avatar: avatar ?? this.avatar,
      access: access ?? this.access,
      model: model ?? this.model,
      thinking: thinking ?? this.thinking,
      paused: paused ?? this.paused,
      isHost: isHost ?? this.isHost,
      workspace: workspace ?? this.workspace,
      unreadCount: unreadCount ?? this.unreadCount,
      waitingCount: waitingCount ?? this.waitingCount,
    );
  }

  factory BotInfo.fromJson(
    Map<String, dynamic> json, {
    String? hostSlug,
  }) {
    final slug = (json['slug'] ?? '').toString();
    final rawName = (json['name'] ?? json['display_name'] ?? slug).toString();
    final rawAvatar = (json['avatar'] ?? json['picture'] ?? '').toString();
    final rawAccess = (json['access'] ?? json['role'] ?? 'readonly').toString();
    final rawModel =
        (json['model'] ?? json['pinned_model'] ?? 'auto').toString();
    final rawThinking =
        (json['thinking'] ?? json['thinking_level'] ?? 'medium').toString();
    final workspace =
        (json['coding_workspace'] ?? json['workspace'] ?? '').toString();
    return BotInfo(
      slug: slug,
      name: rawName.isEmpty ? slug : rawName,
      koreanName: (json['korean_name'] ?? _knownKoreanName(slug)).toString(),
      description: (json['description'] ?? json['role_description'] ?? '')
          .toString(),
      avatar: rawAvatar,
      access: rawAccess,
      model: rawModel.isEmpty ? 'auto' : rawModel,
      thinking: rawThinking.isEmpty ? 'medium' : rawThinking,
      paused: json['paused'] == true || json['state'] == 'paused',
      isHost: json['is_host'] == true ||
          (hostSlug != null && hostSlug.isNotEmpty && hostSlug == slug),
      workspace: workspace,
      unreadCount: _asInt(json['unread_count']),
      waitingCount: _asInt(json['waiting_count']),
    );
  }

  static String _knownKoreanName(String slug) {
    switch (slug.toLowerCase()) {
      case 'jeo':
        return '제오';
      case 'nubi':
        return '누비';
      case 'dalkak':
        return '달칵';
      case 'kkom':
        return '꼼';
      case 'tok':
        return '톡';
      case 'jaekkak':
        return '재깍';
      case 'memo':
        return '메모';
      case 'pixel':
        return '픽셀';
      default:
        return '';
    }
  }
}

/// Multi-bot group room.
@immutable
class RoomInfo {
  const RoomInfo({
    required this.id,
    required this.name,
    this.members = const [],
    this.lastMessage = '',
    this.lastSender = '',
    this.updatedAt = '',
  });

  final String id;
  final String name;
  final List<String> members;
  final String lastMessage;
  final String lastSender;
  final String updatedAt;

  factory RoomInfo.fromJson(Map<String, dynamic> json) {
    final lm = json['last_message'];
    String lastText = '';
    String lastSender = '';
    String updatedAt = (json['updated_at'] ?? json['created_at'] ?? '').toString();
    if (lm is Map<String, dynamic>) {
      lastText = (lm['text'] ?? '').toString();
      lastSender = (lm['sender'] ?? '').toString();
      if (lm['created_at'] != null) {
        updatedAt = lm['created_at'].toString();
      }
    } else if (lm is String) {
      lastText = lm;
    }
    final rawMembers = json['members'];
    final members = rawMembers is List
        ? rawMembers.map((e) => e.toString()).toList(growable: false)
        : const <String>[];
    return RoomInfo(
      id: (json['id'] ?? '').toString(),
      name: (json['name'] ?? json['title'] ?? 'Group').toString(),
      members: members,
      lastMessage: lastText,
      lastSender: lastSender,
      updatedAt: updatedAt,
    );
  }
}

/// Connected Slack or Discord channel.
@immutable
class ChannelInfo {
  const ChannelInfo({
    required this.name,
    required this.kind,
    required this.botSlug,
    this.listening = false,
    this.connected = false,
    this.problems = const [],
  });

  final String name;
  final String kind; // 'slack' | 'discord'
  final String botSlug;
  final bool listening;
  final bool connected;
  final List<String> problems;

  factory ChannelInfo.fromJson(Map<String, dynamic> json) {
    final base = json['channel'] is Map<String, dynamic>
        ? json['channel'] as Map<String, dynamic>
        : json;
    final listener = json['listener'] ?? base['listener'];
    final listening = listener is Map<String, dynamic>
        ? (listener['running'] == true || listener['active'] == true)
        : listener == true;
    final rawProblems = json['problems'] ?? base['problems'];
    final problems = rawProblems is List
        ? rawProblems.map((e) => e.toString()).toList(growable: false)
        : const <String>[];
    final envStatus = json['env_status'];
    bool envReady = false;
    if (envStatus is Map<String, dynamic>) {
      envReady = envStatus.values.every((v) => v == true || v == 'ready');
    }
    return ChannelInfo(
      name: (base['name'] ?? '').toString(),
      kind: (base['kind'] ?? base['provider'] ?? 'slack').toString(),
      botSlug: (base['bot_slug'] ?? base['bot'] ?? '').toString(),
      listening: listening,
      connected: json['connected'] == true || envReady,
      problems: problems,
    );
  }
}

/// HITL confirmation prompt metadata attached to a `needs_confirm` task.
@immutable
class ConfirmCard {
  const ConfirmCard({
    required this.kind,
    required this.botSlug,
    this.agent = '',
    this.model = '',
    this.folder = '',
    required this.question,
    this.options = const [
      'Go ahead',
      'Only test it, change nothing',
      'Cancel this task',
    ],
    this.hasExternalText = false,
  });

  final String kind;
  final String botSlug;
  final String agent;
  final String model;
  final String folder;
  final String question;
  final List<String> options;
  final bool hasExternalText;

  factory ConfirmCard.fromJson(Map<String, dynamic> json) {
    final rawOptions = json['options'] ?? json['choices'];
    final options = rawOptions is List && rawOptions.isNotEmpty
        ? rawOptions.map((e) => e.toString()).toList(growable: false)
        : const [
            'Go ahead',
            'Only test it, change nothing',
            'Cancel this task',
          ];
    return ConfirmCard(
      kind: (json['kind'] ?? 'confirm').toString(),
      botSlug: (json['bot'] ?? json['bot_slug'] ?? '').toString(),
      agent: (json['agent'] ?? '').toString(),
      model: (json['model'] ?? '').toString(),
      folder: (json['folder'] ?? json['workspace'] ?? '').toString(),
      question: (json['question'] ?? json['prompt'] ?? '').toString(),
      options: options,
      hasExternalText: json['has_external_text'] == true ||
          json['from_channel'] == true ||
          json['from_other_bots'] == true,
    );
  }
}

/// One delegated part of a multi-bot Team Run.
@immutable
class TeamPart {
  const TeamPart({
    required this.botSlug,
    required this.summary,
    required this.state,
    this.output = '',
  });

  final String botSlug;
  final String summary;
  final String state;
  final String output;

  factory TeamPart.fromJson(Map<String, dynamic> json) {
    return TeamPart(
      botSlug: (json['bot_slug'] ?? json['bot'] ?? '').toString(),
      summary: (json['summary'] ?? json['task'] ?? json['prompt'] ?? '').toString(),
      state: (json['state'] ?? json['status'] ?? 'done').toString(),
      output: (json['output'] ?? json['result'] ?? '').toString(),
    );
  }
}

/// Task or conversation turn item.
@immutable
class TaskItem {
  const TaskItem({
    required this.id,
    required this.botSlug,
    this.sessionId,
    required this.prompt,
    this.output = '',
    this.error = '',
    required this.state,
    this.model = '',
    this.thinking = '',
    this.dryRun = false,
    this.durationMs = 0,
    required this.createdAt,
    this.confirmCard,
    this.teamParts = const [],
  });

  final int id;
  final String botSlug;
  final String? sessionId;
  final String prompt;
  final String output;
  final String error;
  final String state; // queued | running | needs_confirm | done | failed | cancelled
  final String model;
  final String thinking;
  final bool dryRun;
  final int durationMs;
  final String createdAt;
  final ConfirmCard? confirmCard;
  final List<TeamPart> teamParts;

  bool get isWaiting => state == 'needs_confirm';
  bool get isRunning => state == 'running';
  bool get isQueued => state == 'queued';
  bool get isTeamRun => teamParts.isNotEmpty;
  bool get isTerminal =>
      state == 'done' || state == 'failed' || state == 'cancelled';

  TaskItem copyWith({
    int? id,
    String? botSlug,
    String? sessionId,
    String? prompt,
    String? output,
    String? error,
    String? state,
    String? model,
    String? thinking,
    bool? dryRun,
    int? durationMs,
    String? createdAt,
    ConfirmCard? confirmCard,
    bool clearConfirmCard = false,
    List<TeamPart>? teamParts,
  }) {
    return TaskItem(
      id: id ?? this.id,
      botSlug: botSlug ?? this.botSlug,
      sessionId: sessionId ?? this.sessionId,
      prompt: prompt ?? this.prompt,
      output: output ?? this.output,
      error: error ?? this.error,
      state: state ?? this.state,
      model: model ?? this.model,
      thinking: thinking ?? this.thinking,
      dryRun: dryRun ?? this.dryRun,
      durationMs: durationMs ?? this.durationMs,
      createdAt: createdAt ?? this.createdAt,
      confirmCard: clearConfirmCard ? null : (confirmCard ?? this.confirmCard),
      teamParts: teamParts ?? this.teamParts,
    );
  }

  factory TaskItem.fromJson(Map<String, dynamic> json) {
    final confirmRaw = json['confirm_card'];
    ConfirmCard? confirmCard;
    if (confirmRaw is Map<String, dynamic>) {
      confirmCard = ConfirmCard.fromJson(confirmRaw);
    } else if (json['state'] == 'needs_confirm') {
      confirmCard = ConfirmCard(
        kind: 'confirm',
        botSlug: (json['bot_slug'] ?? json['bot'] ?? '').toString(),
        model: (json['model'] ?? '').toString(),
        folder: (json['workspace'] ?? '').toString(),
        question: (json['confirm_question'] ?? json['prompt'] ?? '').toString(),
      );
    }
    final rawParts = json['team_parts'] ?? json['items'];
    final parts = rawParts is List
        ? rawParts
            .whereType<Map<String, dynamic>>()
            .map(TeamPart.fromJson)
            .toList(growable: false)
        : const <TeamPart>[];
    return TaskItem(
      id: _asInt(json['id']),
      botSlug: (json['bot_slug'] ?? json['bot'] ?? json['host_slug'] ?? '')
          .toString(),
      sessionId: json['session_id']?.toString(),
      prompt: (json['prompt'] ?? json['request'] ?? json['input'] ?? '').toString(),
      output: (json['output'] ?? json['result'] ?? json['answer'] ?? '').toString(),
      error: (json['error'] ?? '').toString(),
      state: (json['state'] ?? json['status'] ?? 'done').toString(),
      model: (json['model'] ?? '').toString(),
      thinking: (json['thinking'] ?? json['thinking_level'] ?? '').toString(),
      dryRun: json['dry_run'] == true,
      durationMs: _asInt(json['duration_ms'] ?? json['elapsed_ms']),
      createdAt: (json['created_at'] ?? json['updated_at'] ?? '').toString(),
      confirmCard: confirmCard,
      teamParts: parts,
    );
  }
}

/// Snapshot of Team orchestrator configuration.
@immutable
class TeamSnapshot {
  const TeamSnapshot({
    this.enabled = true,
    this.hostSlug = 'jeo',
    this.jevMode = 'off',
    this.members = const [],
    this.recentRuns = const [],
  });

  final bool enabled;
  final String hostSlug;
  final String jevMode;
  final List<String> members;
  final List<TaskItem> recentRuns;

  TeamSnapshot copyWith({
    bool? enabled,
    String? hostSlug,
    String? jevMode,
    List<String>? members,
    List<TaskItem>? recentRuns,
  }) {
    return TeamSnapshot(
      enabled: enabled ?? this.enabled,
      hostSlug: hostSlug ?? this.hostSlug,
      jevMode: jevMode ?? this.jevMode,
      members: members ?? this.members,
      recentRuns: recentRuns ?? this.recentRuns,
    );
  }

  factory TeamSnapshot.fromJson(Map<String, dynamic> json) {
    final config = json['config'] is Map<String, dynamic>
        ? json['config'] as Map<String, dynamic>
        : json;
    final rawMembers = json['members'];
    final members = <String>[];
    if (rawMembers is List) {
      for (final m in rawMembers) {
        if (m is String) {
          members.add(m);
        } else if (m is Map<String, dynamic> && m['slug'] != null) {
          members.add(m['slug'].toString());
        }
      }
    }
    final rawRuns = json['recent_runs'] ?? json['runs'];
    final runs = rawRuns is List
        ? rawRuns
            .whereType<Map<String, dynamic>>()
            .map(TaskItem.fromJson)
            .toList(growable: false)
        : const <TaskItem>[];
    return TeamSnapshot(
      enabled: config['enabled'] != false,
      hostSlug: (config['host_slug'] ?? config['host'] ?? 'jeo').toString(),
      jevMode: (config['jev_mode'] ?? json['jev_mode'] ?? 'off').toString(),
      members: members,
      recentRuns: runs,
    );
  }
}

/// Output from team route preview (`/api/ui/team/route-preview`).
@immutable
class RoutePreviewResult {
  const RoutePreviewResult({
    required this.chosenBot,
    required this.reason,
    required this.mode,
    this.subtasks = const [],
  });

  final String chosenBot;
  final String reason;
  final String mode; // direct | delegate | team
  final List<String> subtasks;

  factory RoutePreviewResult.fromJson(Map<String, dynamic> json) {
    final rawSub = json['subtasks'] ?? json['items'] ?? json['parts'];
    final subtasks = <String>[];
    if (rawSub is List) {
      for (final item in rawSub) {
        if (item is String) {
          subtasks.add(item);
        } else if (item is Map<String, dynamic>) {
          final bot = (item['bot_slug'] ?? item['bot'] ?? '').toString();
          final summary =
              (item['summary'] ?? item['task'] ?? item['reason'] ?? '').toString();
          subtasks.add(bot.isNotEmpty ? '$bot: $summary' : summary);
        }
      }
    }
    return RoutePreviewResult(
      chosenBot:
          (json['chosen_bot'] ?? json['bot_slug'] ?? json['bot'] ?? 'jeo')
              .toString(),
      reason: (json['reason'] ?? '').toString(),
      mode: (json['mode'] ?? (subtasks.length > 1 ? 'team' : 'direct'))
          .toString(),
      subtasks: subtasks,
    );
  }
}

/// Pending skill awaiting HITL approval.
@immutable
class PendingSkill {
  const PendingSkill({
    required this.botSlug,
    required this.name,
    required this.sha256,
    this.summary = '',
    this.status = 'needs_confirm',
  });

  final String botSlug;
  final String name;
  final String sha256;
  final String summary;
  final String status;

  String get shortHash => sha256.length > 12 ? sha256.substring(0, 12) : sha256;

  factory PendingSkill.fromJson(Map<String, dynamic> json) {
    return PendingSkill(
      botSlug: (json['bot_slug'] ?? json['bot'] ?? '').toString(),
      name: (json['name'] ?? json['skill'] ?? '').toString(),
      sha256: (json['content_sha256'] ?? json['sha256'] ?? '').toString(),
      summary: (json['summary'] ?? json['description'] ?? '').toString(),
      status: (json['status'] ?? 'needs_confirm').toString(),
    );
  }
}

/// Self-evolving control plane snapshot (`/api/ui/evolve/overview`).
@immutable
class EvolveOverview {
  const EvolveOverview({
    this.jevMode = 'off',
    this.jevDecisions = 0,
    this.rtkSavingsPct = 0,
    this.skillsPending = 0,
    this.skillsQuarantined = 0,
    this.ontologyEntities = 0,
    this.ontologyEdges = 0,
    this.ontologyDriftRatio = 0.0,
    this.kgSizeBytes = 0,
    this.kgCapBytes = 256 * 1024 * 1024,
    this.cuaEnabled = false,
    this.cuaDenials = 0,
    this.pendingSkills = const [],
  });

  final String jevMode; // off | shadow | advisory | enforce
  final int jevDecisions;
  final double rtkSavingsPct;
  final int skillsPending;
  final int skillsQuarantined;
  final int ontologyEntities;
  final int ontologyEdges;
  final double ontologyDriftRatio;
  final int kgSizeBytes;
  final int kgCapBytes;
  final bool cuaEnabled;
  final int cuaDenials;
  final List<PendingSkill> pendingSkills;

  double get kgUsageFraction {
    if (kgCapBytes <= 0) return 0.0;
    return (kgSizeBytes / kgCapBytes).clamp(0.0, 1.0);
  }

  EvolveOverview copyWith({
    String? jevMode,
    int? jevDecisions,
    double? rtkSavingsPct,
    int? skillsPending,
    int? skillsQuarantined,
    int? ontologyEntities,
    int? ontologyEdges,
    double? ontologyDriftRatio,
    int? kgSizeBytes,
    int? kgCapBytes,
    bool? cuaEnabled,
    int? cuaDenials,
    List<PendingSkill>? pendingSkills,
  }) {
    return EvolveOverview(
      jevMode: jevMode ?? this.jevMode,
      jevDecisions: jevDecisions ?? this.jevDecisions,
      rtkSavingsPct: rtkSavingsPct ?? this.rtkSavingsPct,
      skillsPending: skillsPending ?? this.skillsPending,
      skillsQuarantined: skillsQuarantined ?? this.skillsQuarantined,
      ontologyEntities: ontologyEntities ?? this.ontologyEntities,
      ontologyEdges: ontologyEdges ?? this.ontologyEdges,
      ontologyDriftRatio: ontologyDriftRatio ?? this.ontologyDriftRatio,
      kgSizeBytes: kgSizeBytes ?? this.kgSizeBytes,
      kgCapBytes: kgCapBytes ?? this.kgCapBytes,
      cuaEnabled: cuaEnabled ?? this.cuaEnabled,
      cuaDenials: cuaDenials ?? this.cuaDenials,
      pendingSkills: pendingSkills ?? this.pendingSkills,
    );
  }

  factory EvolveOverview.fromJson(Map<String, dynamic> json) {
    final jev = json['jev'] is Map<String, dynamic>
        ? json['jev'] as Map<String, dynamic>
        : const <String, dynamic>{};
    final skills = json['skills'] is Map<String, dynamic>
        ? json['skills'] as Map<String, dynamic>
        : const <String, dynamic>{};
    final ontology = json['ontology'] is Map<String, dynamic>
        ? json['ontology'] as Map<String, dynamic>
        : const <String, dynamic>{};
    final cua = json['cua'] is Map<String, dynamic>
        ? json['cua'] as Map<String, dynamic>
        : const <String, dynamic>{};
    final rawPending = skills['pending_cards'] ?? skills['pending'];
    final pendingList = rawPending is List
        ? rawPending
            .whereType<Map<String, dynamic>>()
            .map(PendingSkill.fromJson)
            .toList(growable: false)
        : const <PendingSkill>[];
    return EvolveOverview(
      jevMode: (jev['mode'] ?? json['jev_mode'] ?? 'off').toString(),
      jevDecisions: _asInt(jev['decisions'] ?? jev['decision_count']),
      rtkSavingsPct: _asDouble(
        jev['rtk_savings_pct'] ?? json['rtk_savings_pct'],
      ),
      skillsPending: _asInt(
        skills['pending_count'] ??
            (rawPending is List ? rawPending.length : 0),
      ),
      skillsQuarantined: _asInt(skills['quarantined_count']),
      ontologyEntities: _asInt(ontology['entity_count'] ?? ontology['entities']),
      ontologyEdges: _asInt(ontology['edge_count'] ?? ontology['edges']),
      ontologyDriftRatio: _asDouble(ontology['drift_ratio']),
      kgSizeBytes: _asInt(ontology['kg_size_bytes'] ?? ontology['db_bytes']),
      kgCapBytes: _asInt(
        ontology['kg_cap_bytes'],
        fallback: 256 * 1024 * 1024,
      ),
      cuaEnabled: cua['enabled'] == true,
      cuaDenials: _asInt(cua['denials'] ?? cua['denied_count']),
      pendingSkills: pendingList,
    );
  }
}

/// Ready/configured AI provider summary (no raw keys ever stored).
@immutable
class ProviderStatus {
  const ProviderStatus({
    required this.id,
    required this.name,
    required this.kind,
    this.ready = false,
    this.isDefault = false,
    this.defaultModel = '',
  });

  final String id;
  final String name;
  final String kind; // oauth | api | local
  final bool ready;
  final bool isDefault;
  final String defaultModel;

  factory ProviderStatus.fromJson(
    Map<String, dynamic> json, {
    required String kind,
  }) {
    final id = (json['id'] ?? json['provider'] ?? json['name'] ?? '').toString();
    return ProviderStatus(
      id: id,
      name: (json['display_name'] ?? json['name'] ?? id).toString(),
      kind: (json['kind'] ?? kind).toString(),
      ready: json['ready'] == true ||
          json['logged_in'] == true ||
          json['has_stored_key'] == true ||
          json['configured'] == true,
      isDefault: json['is_default'] == true || json['default'] == true,
      defaultModel: (json['default_model'] ?? json['model'] ?? '').toString(),
    );
  }
}

/// Unified chat list target (bot DM, group room, or connected channel).
enum ChatTargetKind { bot, room, channel }

@immutable
class ChatTarget {
  const ChatTarget({
    required this.kind,
    required this.id,
    required this.title,
    this.subtitle = '',
    this.avatar = '',
    this.botSlug = '',
    this.waitingCount = 0,
    this.hasUnread = false,
    this.isHost = false,
  });

  final ChatTargetKind kind;
  final String id;
  final String title;
  final String subtitle;
  final String avatar;
  final String botSlug;
  final int waitingCount;
  final bool hasUnread;
  final bool isHost;

  String get key => '${kind.name}:$id';

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      (other is ChatTarget && other.kind == kind && other.id == id);

  @override
  int get hashCode => Object.hash(kind, id);
}

int _asInt(dynamic value, {int fallback = 0}) {
  if (value is int) return value;
  if (value is num) return value.toInt();
  if (value is String) return int.tryParse(value) ?? fallback;
  return fallback;
}

double _asDouble(dynamic value, {double fallback = 0.0}) {
  if (value is double) return value;
  if (value is num) return value.toDouble();
  if (value is String) return double.tryParse(value) ?? fallback;
  return fallback;
}
