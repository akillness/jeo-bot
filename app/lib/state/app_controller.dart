import 'dart:async';

import 'package:flutter/material.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../l10n/strings.dart';
import '../models/models.dart';
import '../services/demo_backend.dart';
import '../services/jeobts_api.dart';

/// Transient notification item rendered by the UI shell.
@immutable
class ToastMessage {
  const ToastMessage({
    required this.id,
    required this.text,
    this.isError = false,
  });

  final int id;
  final String text;
  final bool isError;
}

/// Central app state coordinator for Demo Mode, Local Host, and Paired Device sessions.
class AppController extends ChangeNotifier {
  AppController({
    JeoBtsApi? api,
    DemoBackend? demo,
  })  : _api = api ?? JeoBtsApi(),
        _demo = demo ?? DemoBackend(initialLang: AppLang.ko) {
    _syncFromDemo();
    _ensureDefaultTarget();
  }

  static const String _prefThemeMode = 'jeobts.theme_mode';
  static const String _prefLang = 'jeobts.lang';
  static const String _prefCompactDensity = 'jeobts.compact_density';
  static const String _prefLastBaseUrl = 'jeobts.last_base_url';
  static const int _maxToasts = 4;

  final JeoBtsApi _api;
  final DemoBackend _demo;

  ConnectionConfig _connection = const ConnectionConfig(
    baseUrl: 'http://127.0.0.1:4789',
    mode: ConnectionMode.demo,
    isOwner: true,
    connected: true,
  );
  ThemeMode _themeMode = ThemeMode.system;
  AppLang _lang = AppLang.ko;
  bool _compactDensity = false;

  List<BotInfo> _bots = const [];
  List<RoomInfo> _rooms = const [];
  List<ChannelInfo> _channels = const [];
  List<TaskItem> _tasks = const [];
  TeamSnapshot _team = const TeamSnapshot();
  EvolveOverview _evolve = const EvolveOverview();
  List<ProviderStatus> _providers = const [];

  ChatTarget? _activeTarget;
  int _desktopNavIndex = 0;
  int _mobileNavIndex = 0;
  bool _isBusy = false;

  String _composerThinking = 'medium';
  String _composerModel = 'auto';
  bool _composerRequireConfirm = false;
  bool _composerDryRun = false;
  bool _composerCodingFiles = false;
  String _composerCodingWorkspace = '';

  final Set<int> _pendingConfirmIds = <int>{};
  final List<ToastMessage> _toasts = <ToastMessage>[];
  int _nextToastId = 1;

  StreamSubscription<SseEvent>? _sseSubscription;
  bool _refreshInFlight = false;
  bool _disposed = false;

  ConnectionConfig get connection => _connection;
  ThemeMode get themeMode => _themeMode;
  AppLang get lang => _lang;
  AppStrings get strings => AppStrings.of(_lang);
  bool get compactDensity => _compactDensity;

  List<BotInfo> get bots => List<BotInfo>.unmodifiable(_bots);
  List<RoomInfo> get rooms => List<RoomInfo>.unmodifiable(_rooms);
  List<ChannelInfo> get channels => List<ChannelInfo>.unmodifiable(_channels);
  List<TaskItem> get tasks => List<TaskItem>.unmodifiable(_tasks);
  TeamSnapshot get team => _team;
  EvolveOverview get evolve => _evolve;
  List<ProviderStatus> get providers =>
      List<ProviderStatus>.unmodifiable(_providers);

  ChatTarget? get activeTarget => _activeTarget;
  int get desktopNavIndex => _desktopNavIndex;
  int get mobileNavIndex => _mobileNavIndex;
  bool get isBusy => _isBusy;

  String get composerThinking => _composerThinking;
  String get composerModel => _composerModel;
  bool get composerRequireConfirm => _composerRequireConfirm;
  bool get composerDryRun => _composerDryRun;
  bool get composerCodingFiles => _composerCodingFiles;
  String get composerCodingWorkspace => _composerCodingWorkspace;

  Set<int> get pendingConfirmIds =>
      Set<int>.unmodifiable(_pendingConfirmIds);
  List<ToastMessage> get toasts => List<ToastMessage>.unmodifiable(_toasts);

  int get waitingCount => _tasks.where((t) => t.isWaiting).length;

  /// Unified conversation list combining bots, group rooms, and channels.
  List<ChatTarget> get chatTargets {
    final waitingByBot = <String, int>{};
    for (final task in _tasks) {
      if (task.isWaiting) {
        waitingByBot[task.botSlug] = (waitingByBot[task.botSlug] ?? 0) + 1;
      }
    }

    final targets = <ChatTarget>[];
    for (final bot in _bots) {
      final waiting = waitingByBot[bot.slug] ?? bot.waitingCount;
      targets.add(
        ChatTarget(
          kind: ChatTargetKind.bot,
          id: bot.slug,
          title: bot.displayName(_lang),
          subtitle: bot.isHost
              ? '${strings.leadsTeam}${bot.description.isNotEmpty ? ' · ${bot.description}' : ''}'
              : bot.description,
          avatar: bot.avatarId.isNotEmpty ? bot.avatarId : bot.slug,
          botSlug: bot.slug,
          waitingCount: waiting,
          hasUnread: bot.unreadCount > 0,
          isHost: bot.isHost,
        ),
      );
    }

    for (final room in _rooms) {
      targets.add(
        ChatTarget(
          kind: ChatTargetKind.room,
          id: room.id,
          title: room.name,
          subtitle: room.lastMessage.isNotEmpty
              ? room.lastMessage
              : '${room.members.length} bots',
          avatar: '',
          botSlug: room.members.isNotEmpty ? room.members.first : 'jeo',
        ),
      );
    }

    for (final ch in _channels) {
      targets.add(
        ChatTarget(
          kind: ChatTargetKind.channel,
          id: ch.name,
          title: '#${ch.name}',
          subtitle: '${ch.kind} · @${ch.botSlug}',
          avatar: ch.botSlug,
          botSlug: ch.botSlug,
        ),
      );
    }

    return targets;
  }

  /// Chronological task/message list for the currently selected [activeTarget].
  List<TaskItem> get activeMessages {
    final target = _activeTarget;
    if (target == null) return const [];

    List<TaskItem> filtered;
    switch (target.kind) {
      case ChatTargetKind.bot:
        filtered = _tasks.where((t) {
          final sid = t.sessionId ?? '';
          if (sid.startsWith('room:') || sid.startsWith('channel:')) {
            return false;
          }
          return t.botSlug == target.id;
        }).toList(growable: false);
      case ChatTargetKind.room:
        final key = 'room:${target.id}';
        filtered = _tasks
            .where((t) => t.sessionId == key)
            .toList(growable: false);
      case ChatTargetKind.channel:
        final key = 'channel:${target.id}';
        filtered = _tasks
            .where((t) => t.sessionId == key)
            .toList(growable: false);
    }

    final sorted = [...filtered]..sort((a, b) => a.id.compareTo(b.id));
    return sorted;
  }

  BotInfo? botBySlug(String slug) {
    for (final b in _bots) {
      if (b.slug == slug) return b;
    }
    return null;
  }

  RoomInfo? roomById(String id) {
    for (final r in _rooms) {
      if (r.id == id) return r;
    }
    return null;
  }

  ChannelInfo? channelByName(String name) {
    for (final c in _channels) {
      if (c.name == name) return c;
    }
    return null;
  }

  /// Restores non-sensitive UI preferences (`theme`, `lang`, `density`, and
  /// last host URL only — never raw tokens or session secrets).
  Future<void> loadPrefs() async {
    try {
      final prefs = await SharedPreferences.getInstance();
      final rawTheme = prefs.getString(_prefThemeMode);
      if (rawTheme == 'light') {
        _themeMode = ThemeMode.light;
      } else if (rawTheme == 'dark') {
        _themeMode = ThemeMode.dark;
      } else if (rawTheme == 'system') {
        _themeMode = ThemeMode.system;
      }

      final rawLang = prefs.getString(_prefLang);
      if (rawLang == 'en') {
        _lang = AppLang.en;
      } else if (rawLang == 'ko') {
        _lang = AppLang.ko;
      }
      _demo.setLang(_lang);

      _compactDensity = prefs.getBool(_prefCompactDensity) ?? _compactDensity;

      final savedUrl = prefs.getString(_prefLastBaseUrl);
      if (savedUrl != null &&
          savedUrl.trim().isNotEmpty &&
          JeoBtsApi.isValidBaseUrl(savedUrl)) {
        _connection = _connection.copyWith(
          baseUrl: JeoBtsApi.normalizeBaseUrl(savedUrl),
        );
      }

      if (_connection.isDemo) {
        _syncFromDemo();
      }
      _ensureDefaultTarget();
      _notify();
    } catch (_) {
      // Keep safe defaults if SharedPreferences is unavailable.
    }
  }

  /// Switches immediately into the offline Demo Workspace and drops any live SSE stream.
  void enterDemoMode() {
    _stopSse();
    if (_api.hasSession) {
      unawaited(_api.logout());
    }
    _connection = _connection.copyWith(
      mode: ConnectionMode.demo,
      deviceLabel: '',
      isOwner: true,
      connected: true,
      clearError: true,
    );
    _demo.setLang(_lang);
    _syncFromDemo();
    _ensureDefaultTarget();
    _notify();
  }

  /// Connects to a local or HTTPS JeoBts host with an owner access token.
  ///
  /// The token is never persisted in `SharedPreferences`.
  Future<String?> connectLocal({
    required String baseUrl,
    required String token,
  }) async {
    final validationError = _validateUrlInput(baseUrl);
    if (validationError != null) return validationError;
    if (token.trim().isEmpty) return strings.errMissingToken;

    final normalized = JeoBtsApi.normalizeBaseUrl(baseUrl);
    _isBusy = true;
    _notify();
    try {
      _stopSse();
      await _api.loginWithToken(normalized, token.trim());
      await _saveLastBaseUrl(normalized);
      _connection = ConnectionConfig(
        baseUrl: normalized,
        mode: ConnectionMode.localToken,
        isOwner: true,
        connected: true,
      );
      await refreshAll();
      _startSse();
      return null;
    } on JeoApiException catch (e) {
      final msg = _formatApiError(e);
      _connection = _connection.copyWith(connected: false, lastError: msg);
      showToast(msg, isError: true);
      return msg;
    } catch (e) {
      final msg = e.toString();
      _connection = _connection.copyWith(connected: false, lastError: msg);
      showToast(msg, isError: true);
      return msg;
    } finally {
      _isBusy = false;
      _notify();
    }
  }

  /// Pairs this device using a host URL or `#pair=` link and a 5-minute code.
  Future<String?> pairDevice({
    required String urlOrLink,
    required String code,
    String label = '',
  }) async {
    final parsed = JeoBtsApi.parsePairingInput(urlOrLink);
    final effectiveCode = code.trim().isNotEmpty
        ? code.trim()
        : (parsed.code ?? '');
    final validationError = _validateUrlInput(parsed.baseUrl);
    if (validationError != null) return validationError;
    if (effectiveCode.isEmpty) return strings.errMissingCode;

    final normalized = JeoBtsApi.normalizeBaseUrl(parsed.baseUrl);
    _isBusy = true;
    _notify();
    try {
      _stopSse();
      final res = await _api.pairWithCode(
        normalized,
        effectiveCode,
        label: label.trim(),
      );
      await _saveLastBaseUrl(normalized);
      final deviceRaw = res['device'];
      final returnedLabel = deviceRaw is Map<String, dynamic>
          ? (deviceRaw['label'] ?? label).toString()
          : label.trim();
      _connection = ConnectionConfig(
        baseUrl: normalized,
        mode: ConnectionMode.pairedDevice,
        deviceLabel: returnedLabel,
        isOwner: false,
        connected: true,
      );
      await refreshAll();
      _startSse();
      return null;
    } on JeoApiException catch (e) {
      final msg = _formatApiError(e);
      _connection = _connection.copyWith(connected: false, lastError: msg);
      showToast(msg, isError: true);
      return msg;
    } catch (e) {
      final msg = e.toString();
      _connection = _connection.copyWith(connected: false, lastError: msg);
      showToast(msg, isError: true);
      return msg;
    } finally {
      _isBusy = false;
      _notify();
    }
  }

  /// Refreshes workspace data from the Demo backend or connected JeoBts host.
  Future<void> refreshAll() async {
    if (_disposed) return;
    if (_connection.isDemo) {
      _syncFromDemo();
      _ensureDefaultTarget();
      _notify();
      return;
    }
    if (_refreshInFlight) return;
    _refreshInFlight = true;
    try {
      Map<String, dynamic>? stateRes;
      Map<String, dynamic>? orchRes;
      List<TaskItem>? tasksRes;
      TeamSnapshot? teamRes;
      EvolveOverview? evolveRes;
      List<ProviderStatus>? providersRes;
      Object? firstError;

      await Future.wait<void>([
        () async {
          try {
            stateRes = await _api.fetchState();
          } catch (e) {
            firstError ??= e;
          }
        }(),
        () async {
          try {
            orchRes = await _api.fetchOrch();
          } catch (e) {
            firstError ??= e;
          }
        }(),
        () async {
          try {
            tasksRes = await _api.fetchTasks(limit: 150);
          } catch (e) {
            firstError ??= e;
          }
        }(),
        () async {
          try {
            teamRes = await _api.fetchTeam();
          } catch (_) {
            // Optional on restricted scopes.
          }
        }(),
        () async {
          try {
            evolveRes = await _api.fetchEvolve();
          } catch (_) {
            // Optional on restricted scopes.
          }
        }(),
        () async {
          try {
            providersRes = await _api.fetchProviders();
          } catch (_) {
            // Optional on restricted scopes.
          }
        }(),
      ]);

      if (_disposed) return;

      if (teamRes != null) {
        _team = teamRes!;
      }

      if (stateRes != null) {
        final rawOwner = stateRes!['is_owner'];
        if (rawOwner is bool) {
          _connection = _connection.copyWith(isOwner: rawOwner);
        }
        final hostSlug = _team.hostSlug.isNotEmpty
            ? _team.hostSlug
            : stateRes!['active_bot']?.toString();
        final rawBots = stateRes!['bots'];
        if (rawBots is List) {
          _bots = rawBots
              .whereType<Map<String, dynamic>>()
              .map((b) => BotInfo.fromJson(b, hostSlug: hostSlug))
              .toList(growable: false);
        }
      }

      if (orchRes != null) {
        final rawRooms = orchRes!['rooms'];
        if (rawRooms is List) {
          _rooms = rawRooms
              .whereType<Map<String, dynamic>>()
              .map(RoomInfo.fromJson)
              .toList(growable: false);
        }
        final rawChannels = orchRes!['channels'];
        if (rawChannels is List) {
          _channels = rawChannels
              .whereType<Map<String, dynamic>>()
              .map(ChannelInfo.fromJson)
              .toList(growable: false);
        }
      }

      if (tasksRes != null) {
        _tasks = tasksRes!;
      }
      if (evolveRes != null) {
        _evolve = evolveRes!;
      }
      if (providersRes != null) {
        _providers = providersRes!;
      }

      final anySuccess = stateRes != null ||
          orchRes != null ||
          tasksRes != null ||
          teamRes != null ||
          evolveRes != null ||
          providersRes != null;

      if (anySuccess) {
        _connection = _connection.copyWith(connected: true, clearError: true);
      } else if (firstError != null) {
        final msg = firstError is JeoApiException
            ? _formatApiError(firstError! as JeoApiException)
            : firstError.toString();
        _connection = _connection.copyWith(connected: false, lastError: msg);
      }

      _ensureDefaultTarget();
    } finally {
      _refreshInFlight = false;
      _notify();
    }
  }

  /// Signs out from the active host session and returns cleanly to Demo Mode.
  Future<void> signOut() async {
    _stopSse();
    if (!_connection.isDemo) {
      await _api.logout();
    }
    _connection = _connection.copyWith(
      mode: ConnectionMode.demo,
      deviceLabel: '',
      isOwner: true,
      connected: true,
      clearError: true,
    );
    _demo.setLang(_lang);
    _syncFromDemo();
    _ensureDefaultTarget();
    _notify();
  }

  void selectTarget(ChatTarget? target) {
    _activeTarget = target;
    _notify();
  }

  void setDesktopNavIndex(int index) {
    if (_desktopNavIndex == index) return;
    _desktopNavIndex = index;
    _notify();
  }

  void setMobileNavIndex(int index) {
    if (_mobileNavIndex == index) return;
    _mobileNavIndex = index;
    _notify();
  }

  void startNewConversation() {
    resetComposerOptions();
    _desktopNavIndex = 0;
    _mobileNavIndex = 0;
    final host = botBySlug('jeo') ?? (_bots.isNotEmpty ? _bots.first : null);
    if (host != null && _activeTarget == null) {
      _activeTarget = _targetForBot(host);
    }
    _notify();
  }

  void setThemeMode(ThemeMode mode) {
    if (_themeMode == mode) return;
    _themeMode = mode;
    _notify();
    unawaited(_saveString(_prefThemeMode, switch (mode) {
      ThemeMode.light => 'light',
      ThemeMode.dark => 'dark',
      ThemeMode.system => 'system',
    }));
  }

  void setLang(AppLang lang) {
    if (_lang == lang) return;
    _lang = lang;
    _demo.setLang(lang);
    if (_connection.isDemo) {
      _syncFromDemo();
      _ensureDefaultTarget();
    }
    _notify();
    unawaited(_saveString(_prefLang, lang == AppLang.ko ? 'ko' : 'en'));
  }

  void setCompactDensity(bool compact) {
    if (_compactDensity == compact) return;
    _compactDensity = compact;
    _notify();
    unawaited(_saveBool(_prefCompactDensity, compact));
  }

  void setComposerOptions({
    String? thinking,
    String? model,
    bool? requireConfirm,
    bool? dryRun,
    bool? codingFiles,
    String? codingWorkspace,
  }) {
    if (thinking != null) _composerThinking = thinking;
    if (model != null) _composerModel = model;
    if (requireConfirm != null) _composerRequireConfirm = requireConfirm;
    if (dryRun != null) _composerDryRun = dryRun;
    if (codingFiles != null) {
      _composerCodingFiles = codingFiles;
      if (codingFiles) {
        _composerRequireConfirm = true;
      }
    }
    if (codingWorkspace != null) {
      _composerCodingWorkspace = codingWorkspace;
    }
    _notify();
  }

  void resetComposerOptions() {
    _composerThinking = 'medium';
    _composerModel = 'auto';
    _composerRequireConfirm = false;
    _composerDryRun = false;
    _composerCodingFiles = false;
    _composerCodingWorkspace = '';
    _notify();
  }

  Future<void> sendMessage(String text) async {
    final trimmed = text.trim();
    if (trimmed.isEmpty) return;

    _ensureDefaultTarget();
    final target = _activeTarget;
    final botSlug = switch (target?.kind) {
      ChatTargetKind.room =>
        target!.botSlug.isNotEmpty ? target.botSlug : 'jeo',
      ChatTargetKind.channel =>
        target!.botSlug.isNotEmpty ? target.botSlug : 'tok',
      ChatTargetKind.bot => target!.id,
      null => _bots.isNotEmpty ? _bots.first.slug : 'jeo',
    };
    final sessionId = switch (target?.kind) {
      ChatTargetKind.room => 'room:${target!.id}',
      ChatTargetKind.channel => 'channel:${target!.id}',
      _ => null,
    };

    if (_connection.isDemo) {
      _demo.sendMessage(
        botSlug: botSlug,
        prompt: trimmed,
        sessionId: sessionId,
        model: _composerModel,
        thinking: _composerThinking,
        dryRun: _composerDryRun,
        requireConfirm: _composerRequireConfirm,
        codingFiles: _composerCodingFiles,
        codingWorkspace: _composerCodingWorkspace,
        lang: _lang,
      );
      _syncFromDemo();
      _ensureDefaultTarget();
      _notify();
      return;
    }

    _isBusy = true;
    _notify();
    try {
      if (target?.kind == ChatTargetKind.room) {
        await _api.postRoom(target!.id, trimmed);
      } else {
        final created = await _api.sendTask(
          botSlug: botSlug,
          prompt: trimmed,
          sessionId: sessionId,
          model: _composerModel,
          thinking: _composerThinking,
          dryRun: _composerDryRun,
          requireConfirm: _composerRequireConfirm,
          codingFiles: _composerCodingFiles,
          codingWorkspace: _composerCodingWorkspace,
        );
        if (created != null) {
          _upsertTask(created);
        }
      }
      await refreshAll();
    } on JeoApiException catch (e) {
      showToast(_formatApiError(e), isError: true);
    } catch (e) {
      showToast(e.toString(), isError: true);
    } finally {
      _isBusy = false;
      _notify();
    }
  }

  Future<void> confirmTask(int taskId, int choiceIndex) async {
    if (_pendingConfirmIds.contains(taskId)) return;
    _pendingConfirmIds.add(taskId);
    _notify();
    try {
      if (_connection.isDemo) {
        _demo.confirmTask(taskId, choiceIndex, lang: _lang);
        _syncFromDemo();
        _ensureDefaultTarget();
        return;
      }
      await _api.confirmTask(taskId, choiceIndex);
      await refreshAll();
    } on JeoApiException catch (e) {
      showToast(_formatApiError(e), isError: true);
    } catch (e) {
      showToast(e.toString(), isError: true);
    } finally {
      _pendingConfirmIds.remove(taskId);
      _notify();
    }
  }

  Future<void> cancelTask(int taskId) async {
    try {
      if (_connection.isDemo) {
        _demo.cancelTask(taskId, lang: _lang);
        _syncFromDemo();
        _ensureDefaultTarget();
        _notify();
        return;
      }
      await _api.cancelTask(taskId);
      await refreshAll();
    } on JeoApiException catch (e) {
      showToast(_formatApiError(e), isError: true);
    } catch (e) {
      showToast(e.toString(), isError: true);
    }
  }

  Future<RoutePreviewResult?> previewRoute(String text) async {
    final trimmed = text.trim();
    if (trimmed.isEmpty) return null;
    if (_connection.isDemo) {
      return _demo.previewRoute(trimmed, lang: _lang);
    }
    try {
      return await _api.routePreview(trimmed);
    } on JeoApiException catch (e) {
      showToast(_formatApiError(e), isError: true);
      return null;
    } catch (e) {
      showToast(e.toString(), isError: true);
      return null;
    }
  }

  Future<void> setJevMode(String mode) async {
    if (_connection.isDemo) {
      _demo.setJevMode(mode);
      _syncFromDemo();
      _notify();
      return;
    }
    if (!_connection.isOwner) {
      showToast(strings.jevOwnerNote, isError: true);
      return;
    }
    try {
      await _api.setJevMode(mode);
      await refreshAll();
    } on JeoApiException catch (e) {
      showToast(_formatApiError(e), isError: true);
    } catch (e) {
      showToast(e.toString(), isError: true);
    }
  }

  void showToast(String text, {bool isError = false}) {
    final trimmed = text.trim();
    if (trimmed.isEmpty) return;
    _toasts.add(
      ToastMessage(id: _nextToastId++, text: trimmed, isError: isError),
    );
    while (_toasts.length > _maxToasts) {
      _toasts.removeAt(0);
    }
    _notify();
  }

  void dismissToast(int id) {
    final before = _toasts.length;
    _toasts.removeWhere((t) => t.id == id);
    if (_toasts.length != before) {
      _notify();
    }
  }

  @override
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    _stopSse();
    _api.dispose();
    super.dispose();
  }

  void _syncFromDemo() {
    _bots = _demo.bots;
    _rooms = _demo.rooms;
    _channels = _demo.channels;
    _tasks = _demo.tasks;
    _team = _demo.team;
    _evolve = _demo.evolve;
    _providers = _demo.providers;
  }

  void _ensureDefaultTarget() {
    final targets = chatTargets;
    if (targets.isEmpty) {
      _activeTarget = null;
      return;
    }
    final current = _activeTarget;
    if (current != null) {
      for (final candidate in targets) {
        if (candidate == current) {
          _activeTarget = candidate;
          return;
        }
      }
    }
    _activeTarget = targets.firstWhere(
      (t) => t.kind == ChatTargetKind.bot && t.id == 'jeo',
      orElse: () => targets.first,
    );
  }

  ChatTarget _targetForBot(BotInfo bot) {
    return ChatTarget(
      kind: ChatTargetKind.bot,
      id: bot.slug,
      title: bot.displayName(_lang),
      subtitle: bot.description,
      avatar: bot.avatarId.isNotEmpty ? bot.avatarId : bot.slug,
      botSlug: bot.slug,
      waitingCount: bot.waitingCount,
      hasUnread: bot.unreadCount > 0,
      isHost: bot.isHost,
    );
  }

  void _upsertTask(TaskItem task) {
    final idx = _tasks.indexWhere((t) => t.id == task.id);
    if (idx >= 0) {
      _tasks = [
        for (var i = 0; i < _tasks.length; i++) i == idx ? task : _tasks[i],
      ];
    } else {
      _tasks = [..._tasks, task];
    }
  }

  void _startSse() {
    _stopSse();
    if (_disposed || _connection.isDemo || !_api.hasSession) return;
    _sseSubscription = _api.connectSse().listen(
      _handleSseEvent,
      onError: (Object err) {
        if (_disposed) return;
        final msg = err is JeoApiException
            ? _formatApiError(err)
            : err.toString();
        _connection = _connection.copyWith(connected: false, lastError: msg);
        _notify();
      },
    );
  }

  void _stopSse() {
    final sub = _sseSubscription;
    _sseSubscription = null;
    if (sub != null) {
      unawaited(sub.cancel());
    }
  }

  void _handleSseEvent(SseEvent event) {
    if (_disposed) return;
    if (!_connection.connected || _connection.lastError != null) {
      _connection = _connection.copyWith(connected: true, clearError: true);
    }

    final rawTask = event.data['task'];
    if (rawTask is Map<String, dynamic>) {
      _upsertTask(TaskItem.fromJson(rawTask));
      _ensureDefaultTarget();
      _notify();
    }

    switch (event.event) {
      case 'snapshot':
      case 'task_update':
      case 'needs_confirm':
      case 'room_message':
      case 'session_update':
      case 'team_update':
        unawaited(refreshAll());
      case 'evolve_update':
        unawaited(_refreshEvolveOnly());
      default:
        break;
    }
  }

  Future<void> _refreshEvolveOnly() async {
    if (_disposed || _connection.isDemo) return;
    try {
      final latest = await _api.fetchEvolve();
      if (_disposed) return;
      _evolve = latest;
      _notify();
    } catch (_) {
      // Keep previous snapshot on transient errors.
    }
  }

  String? _validateUrlInput(String rawUrl) {
    final trimmed = rawUrl.trim();
    if (trimmed.isEmpty) return strings.errInvalidUrl;
    final normalized = JeoBtsApi.normalizeBaseUrl(trimmed);
    final uri = Uri.tryParse(normalized);
    if (uri != null &&
        uri.scheme.toLowerCase() == 'http' &&
        !JeoBtsApi.isLoopbackUrl(normalized)) {
      return strings.errCleartextRemote;
    }
    if (!JeoBtsApi.isValidBaseUrl(trimmed)) {
      return strings.errInvalidUrl;
    }
    return null;
  }

  String _formatApiError(JeoApiException e) {
    if (e.code == 'insecure_url') return strings.errCleartextRemote;
    if (e.code == 'invalid_url') return strings.errInvalidUrl;
    if (e.code == 'missing_code') return strings.errMissingCode;
    if (e.code == 'missing_token') return strings.errMissingToken;
    return e.message;
  }

  Future<void> _saveLastBaseUrl(String url) async {
    await _saveString(_prefLastBaseUrl, url);
  }

  Future<void> _saveString(String key, String value) async {
    try {
      final prefs = await SharedPreferences.getInstance();
      await prefs.setString(key, value);
    } catch (_) {
      // Best-effort preference persistence.
    }
  }

  Future<void> _saveBool(String key, bool value) async {
    try {
      final prefs = await SharedPreferences.getInstance();
      await prefs.setBool(key, value);
    } catch (_) {
      // Best-effort preference persistence.
    }
  }

  void _notify() {
    if (!_disposed) {
      notifyListeners();
    }
  }
}
