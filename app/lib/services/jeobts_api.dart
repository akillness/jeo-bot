import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:math';

import '../models/models.dart';

/// Result of parsing a JeoBts host URL, `#pair=` link, or `jeobts://pair?...` URI.
class ParsedPairingUrl {
  const ParsedPairingUrl({
    required this.baseUrl,
    this.code,
    this.hostName,
    this.hostOs,
  });

  final String baseUrl;
  final String? code;
  final String? hostName;
  final HostOsKind? hostOs;
}

/// One parsed Server-Sent Event frame from `/api/ui/events`.
class SseEvent {
  const SseEvent({
    required this.event,
    required this.data,
  });

  final String event;
  final Map<String, dynamic> data;
}

/// Structured HTTP or client-side error returned by [JeoBtsApi].
class JeoApiException implements Exception {
  const JeoApiException(this.status, this.code, this.message);

  final int status;
  final String code;
  final String message;

  @override
  String toString() => message;
}

/// HTTP + SSE client for the JeoBts web UI API (`/api/ui/*`).
///
/// Security invariants:
/// - Never puts tokens, session IDs, or pairing codes in URL query parameters.
/// - Allows cleartext `http://` only for loopback hosts (`127.0.0.1`,
///   `localhost`, `[::1]`, `10.0.2.2`), RFC1918 LAN, Tailscale CGNAT
///   (`100.64.0.0/10`), and IPv6 link-local/ULA (`fe80::/10`, `fc00::/7`);
///   all public hosts must use `https://`.
/// - Keeps session cookies and CSRF tokens strictly in memory.
class JeoBtsApi {
  JeoBtsApi({HttpClient? client})
      : _client = client ??
            (HttpClient()..connectionTimeout = const Duration(seconds: 15));

  static const String _ownerCookieName = 'jeo_ui_session';
  static const String _deviceCookieName = 'jeo_ui_device';
  static const Duration _requestTimeout = Duration(seconds: 30);
  static const int _maxSseBackoffSeconds = 30;

  final HttpClient _client;
  final Random _rng = Random.secure();

  String? _baseUrl;
  String? _cookieName;
  String? _cookieValue;
  String? _csrfToken;
  bool _disposed = false;

  StreamController<SseEvent>? _sseController;
  HttpClientRequest? _activeSseRequest;
  Timer? _sseReconnectTimer;
  bool _sseActive = false;
  int _sseRetryAttempt = 0;

  String? get baseUrl => _baseUrl;

  bool get hasSession =>
      _baseUrl != null &&
      _cookieName != null &&
      _cookieValue != null &&
      _cookieValue!.isNotEmpty;

  /// Parses a plain host URL, `#pair=` / `?pair=` link, or deep-link URI such as
  /// `jeobts://pair?server=https://my-mac.ts.net&code=ABCDE-FGHIJ&name=Mac&os=macos`.
  static ParsedPairingUrl parsePairingInput(String input) {
    final trimmed = input.trim();
    if (trimmed.isEmpty) {
      return const ParsedPairingUrl(baseUrl: '');
    }

    final uri = Uri.tryParse(trimmed);
    if (uri != null && uri.scheme.toLowerCase() == 'jeobts') {
      final serverParam = _extractParam(
        uri.query,
        const ['server', 'host'],
      );
      final code = _extractParam(uri.query, const ['code', 'pair']);
      final name = _extractParam(uri.query, const ['name', 'label']);
      final osRaw = _extractParam(uri.query, const ['os']);
      return ParsedPairingUrl(
        baseUrl: serverParam != null ? normalizeBaseUrl(serverParam) : '',
        code: (code != null && code.trim().isNotEmpty) ? code.trim() : null,
        hostName:
            (name != null && name.trim().isNotEmpty) ? name.trim() : null,
        hostOs: (osRaw != null && osRaw.trim().isNotEmpty)
            ? HostOsKind.fromWire(osRaw)
            : null,
      );
    }

    String? code;
    if (uri != null) {
      code = _extractPairCodeFromFragment(uri.fragment);
      code ??= _extractPairCodeFromQuery(uri.query);
    } else {
      final hashIdx = trimmed.indexOf('#');
      if (hashIdx >= 0 && hashIdx + 1 < trimmed.length) {
        code = _extractPairCodeFromFragment(trimmed.substring(hashIdx + 1));
      }
      if (code == null) {
        final queryIdx = trimmed.indexOf('?');
        if (queryIdx >= 0 && queryIdx + 1 < trimmed.length) {
          final end = hashIdx > queryIdx ? hashIdx : trimmed.length;
          code = _extractPairCodeFromQuery(
            trimmed.substring(queryIdx + 1, end),
          );
        }
      }
    }

    final normalized = normalizeBaseUrl(trimmed);
    return ParsedPairingUrl(
      baseUrl: normalized,
      code: (code != null && code.trim().isNotEmpty) ? code.trim() : null,
    );
  }

  /// True for `http`/`https` URLs pointing to a local loopback host or the
  /// Android emulator host bridge (`10.0.2.2`).
  static bool isLoopbackUrl(String url) {
    final uri = Uri.tryParse(url.trim());
    if (uri == null) return false;
    final scheme = uri.scheme.toLowerCase();
    if (scheme != 'http' && scheme != 'https') return false;
    final host = _stripIpv6Brackets(uri.host.toLowerCase());
    if (host.isEmpty) return false;
    return host == '127.0.0.1' ||
        host == 'localhost' ||
        host == '::1' ||
        host == '10.0.2.2';
  }

  /// True for loopback, RFC1918 private LAN, Tailscale CGNAT (`100.64.0.0/10`),
  /// IPv6 link-local (`fe80::/10`), and IPv6 ULA (`fc00::/7`).
  static bool isPrivateNetworkUrl(String url) {
    final uri = Uri.tryParse(url.trim());
    if (uri == null) return false;
    final scheme = uri.scheme.toLowerCase();
    if (scheme != 'http' && scheme != 'https') return false;
    if (isLoopbackUrl(url)) return true;

    final host = _stripIpv6Zone(_stripIpv6Brackets(uri.host.toLowerCase()));
    if (host.isEmpty) return false;

    final ipv4 = _parseIpv4Octets(host);
    if (ipv4 != null) {
      final a = ipv4[0];
      final b = ipv4[1];
      if (a == 10) return true; // 10.0.0.0/8
      if (a == 172 && b >= 16 && b <= 31) return true; // 172.16.0.0/12
      if (a == 192 && b == 168) return true; // 192.168.0.0/16
      if (a == 100 && b >= 64 && b <= 127) return true; // 100.64.0.0/10
      return false;
    }

    final firstHextet = _parseIpv6FirstHextet(host);
    if (firstHextet != null) {
      // fe80::/10 (link-local) and fc00::/7 (ULA, incl. fd7a:115c:a1e0::/48)
      if (firstHextet >= 0xfe80 && firstHextet <= 0xfebf) return true;
      if (firstHextet >= 0xfc00 && firstHextet <= 0xfdff) return true;
    }
    return false;
  }

  /// Classifies the network transport used to reach [url].
  static HostTransportKind classifyTransport(String url) {
    final uri = Uri.tryParse(url.trim());
    if (uri == null) return HostTransportKind.https;
    if (isLoopbackUrl(url)) return HostTransportKind.local;

    final host = _stripIpv6Zone(_stripIpv6Brackets(uri.host.toLowerCase()));
    final ipv4 = _parseIpv4Octets(host);
    if (ipv4 != null) {
      if (ipv4[0] == 100 && ipv4[1] >= 64 && ipv4[1] <= 127) {
        return HostTransportKind.tailscale;
      }
      if (ipv4[0] == 10 ||
          (ipv4[0] == 172 && ipv4[1] >= 16 && ipv4[1] <= 31) ||
          (ipv4[0] == 192 && ipv4[1] == 168)) {
        return HostTransportKind.lan;
      }
    } else if (_isTailscaleIpv6(host) || host.endsWith('.ts.net')) {
      return HostTransportKind.tailscale;
    } else if (isPrivateNetworkUrl(url) &&
        uri.scheme.toLowerCase() == 'http') {
      return HostTransportKind.lan;
    }

    if (uri.scheme.toLowerCase() == 'https') {
      return HostTransportKind.https;
    }
    return isPrivateNetworkUrl(url)
        ? HostTransportKind.lan
        : HostTransportKind.https;
  }

  /// Builds a canonical `jeobts://pair?...` deep-link URI for QR/clipboard pairing.
  static String buildJeobtsPairUri({
    required String baseUrl,
    required String code,
    String? name,
    HostOsKind? os,
  }) {
    final params = <String, String>{
      'server': normalizeBaseUrl(baseUrl),
      'code': code.trim(),
      if (name != null && name.trim().isNotEmpty) 'name': name.trim(),
      if (os != null && os != HostOsKind.other) 'os': os.wireName,
    };
    return Uri(
      scheme: 'jeobts',
      host: 'pair',
      queryParameters: params,
    ).toString();
  }

  /// Validates that [url] is a parseable `http`/`https` base URL with a host,
  /// rejecting public cleartext `http://`, embedded userinfo, and any remaining
  /// query/fragment after stripping.
  static bool isValidBaseUrl(String url) {
    final trimmed = url.trim();
    if (trimmed.isEmpty || _containsWhitespaceOrControl(trimmed)) {
      return false;
    }

    final rawUri = Uri.tryParse(trimmed);
    if (rawUri == null || !rawUri.hasAuthority || rawUri.userInfo.isNotEmpty) {
      return false;
    }

    final normalized = normalizeBaseUrl(trimmed);
    if (normalized.isEmpty) return false;

    final uri = Uri.tryParse(normalized);
    if (uri == null) return false;
    final scheme = uri.scheme.toLowerCase();
    if (scheme != 'http' && scheme != 'https') return false;
    if (!uri.hasAuthority || uri.host.isEmpty) return false;
    if (uri.userInfo.isNotEmpty || uri.hasQuery || uri.hasFragment) {
      return false;
    }
    if (normalized.contains('?') || normalized.contains('#')) {
      return false;
    }
    if (uri.hasPort && (uri.port < 1 || uri.port > 65535)) {
      return false;
    }
    if (scheme == 'http' &&
        !isLoopbackUrl(normalized) &&
        !isPrivateNetworkUrl(normalized)) {
      return false;
    }
    return true;
  }

  /// Trims whitespace and removes fragment, query, and trailing slashes.
  static String normalizeBaseUrl(String url) {
    final trimmed = url.trim();
    if (trimmed.isEmpty) return '';

    final uri = Uri.tryParse(trimmed);
    if (uri == null || uri.scheme.isEmpty || uri.host.isEmpty) {
      var fallback = trimmed;
      final hashIdx = fallback.indexOf('#');
      if (hashIdx >= 0) fallback = fallback.substring(0, hashIdx);
      final queryIdx = fallback.indexOf('?');
      if (queryIdx >= 0) fallback = fallback.substring(0, queryIdx);
      while (fallback.endsWith('/')) {
        fallback = fallback.substring(0, fallback.length - 1);
      }
      return fallback;
    }

    var path = uri.path;
    while (path.endsWith('/')) {
      path = path.substring(0, path.length - 1);
    }

    final cleaned = Uri(
      scheme: uri.scheme.toLowerCase(),
      userInfo: uri.userInfo.isNotEmpty ? uri.userInfo : null,
      host: _stripIpv6Brackets(uri.host),
      port: uri.hasPort ? uri.port : null,
      path: path,
    );
    var out = cleaned.toString();
    final hashIdx = out.indexOf('#');
    if (hashIdx >= 0) out = out.substring(0, hashIdx);
    final queryIdx = out.indexOf('?');
    if (queryIdx >= 0) out = out.substring(0, queryIdx);
    while (out.endsWith('/')) {
      out = out.substring(0, out.length - 1);
    }
    return out;
  }

  /// Exchanges a local owner token for an in-memory session cookie and CSRF token.
  Future<void> loginWithToken(String baseUrl, String token) async {
    final normalized = _validateAndNormalize(baseUrl);
    final trimmedToken = token.trim();
    if (trimmedToken.isEmpty) {
      throw const JeoApiException(
        400,
        'missing_token',
        'Access token is required.',
      );
    }

    final res = await _sendJson(
      'POST',
      normalized,
      '/api/ui/auth',
      body: {'token': trimmedToken},
      includeAuth: false,
      includeMutationHeaders: false,
      captureCookieName: _ownerCookieName,
    );

    if (res.cookieValue == null || res.cookieValue!.isEmpty) {
      throw const JeoApiException(
        401,
        'missing_session',
        'Host did not return a session cookie.',
      );
    }

    _baseUrl = normalized;
    _cookieName = res.cookieName ?? _ownerCookieName;
    _cookieValue = res.cookieValue;
    final csrf = res.body['csrf_token']?.toString().trim() ?? '';
    _csrfToken = csrf.isNotEmpty ? csrf : null;
  }

  /// Exchanges a 5-minute single-use pairing code for a paired device cookie.
  Future<Map<String, dynamic>> pairWithCode(
    String baseUrl,
    String code, {
    String label = '',
  }) async {
    final normalized = _validateAndNormalize(baseUrl);
    final trimmedCode = code.trim();
    if (trimmedCode.isEmpty) {
      throw const JeoApiException(
        400,
        'missing_code',
        'Pairing code is required.',
      );
    }

    final res = await _sendJson(
      'POST',
      normalized,
      '/api/ui/pair',
      body: {
        'code': trimmedCode,
        'label': label.trim(),
      },
      includeAuth: false,
      includeMutationHeaders: false,
      captureCookieName: _deviceCookieName,
    );

    if (res.cookieValue == null || res.cookieValue!.isEmpty) {
      throw const JeoApiException(
        401,
        'missing_device_session',
        'Host did not return a device session cookie.',
      );
    }

    _baseUrl = normalized;
    _cookieName = res.cookieName ?? _deviceCookieName;
    _cookieValue = res.cookieValue;
    final csrf = res.body['csrf_token']?.toString().trim() ?? '';
    _csrfToken = csrf.isNotEmpty ? csrf : null;
    return res.body;
  }

  Future<Map<String, dynamic>> fetchState() =>
      _authedRequest('GET', '/api/ui/state');

  Future<Map<String, dynamic>> fetchOrch() =>
      _authedRequest('GET', '/api/ui/orch');

  Future<List<TaskItem>> fetchConversation(String convId) async {
    final res = await _authedRequest(
      'GET',
      '/api/ui/tasks',
      query: {'conversation': convId},
    );
    return _parseTaskList(res);
  }

  Future<List<TaskItem>> fetchTasks({
    String? bot,
    String? state,
    int limit = 100,
  }) async {
    final query = <String, String>{
      'limit': limit.clamp(1, 500).toString(),
      if (bot != null && bot.trim().isNotEmpty) 'bot': bot.trim(),
      if (state != null && state.trim().isNotEmpty) 'state': state.trim(),
    };
    final res = await _authedRequest('GET', '/api/ui/tasks', query: query);
    return _parseTaskList(res);
  }

  Future<TeamSnapshot> fetchTeam() async {
    final res = await _authedRequest('GET', '/api/ui/team');
    return TeamSnapshot.fromJson(res);
  }

  Future<EvolveOverview> fetchEvolve({String? bot}) async {
    final query = <String, String>{
      if (bot != null && bot.trim().isNotEmpty) 'bot': bot.trim(),
    };
    final res = await _authedRequest(
      'GET',
      '/api/ui/evolve/overview',
      query: query.isEmpty ? null : query,
    );
    return EvolveOverview.fromJson(res);
  }

  Future<List<ProviderStatus>> fetchProviders() async {
    final res = await _authedRequest('GET', '/api/ui/providers');
    final items = <ProviderStatus>[];
    final seenIds = <String>{};

    void addAll(dynamic raw, {required String defaultKind}) {
      List<dynamic> list = const [];
      if (raw is List) {
        list = raw;
      } else if (raw is Map<String, dynamic>) {
        final nested = raw['agents'] ?? raw['providers'] ?? raw['items'];
        if (nested is List) {
          list = nested;
        }
      }
      for (final entry in list) {
        if (entry is! Map<String, dynamic>) continue;
        final rawId =
            (entry['id'] ?? entry['provider'] ?? entry['name'] ?? '')
                .toString()
                .toLowerCase();
        final inferredKind =
            (rawId == 'ollama' || entry['kind']?.toString() == 'local')
                ? 'local'
                : defaultKind;
        final status = ProviderStatus.fromJson(entry, kind: inferredKind);
        if (status.id.isEmpty || !seenIds.add(status.id)) continue;
        items.add(status);
      }
    }

    addAll(res['oauth_providers'], defaultKind: 'oauth');
    addAll(res['oauth_agents'], defaultKind: 'oauth');
    addAll(res['api_providers'], defaultKind: 'api');
    return items;
  }

  Future<TaskItem?> sendTask({
    required String botSlug,
    required String prompt,
    String? sessionId,
    String model = 'auto',
    String thinking = 'medium',
    bool dryRun = false,
    bool requireConfirm = false,
    bool codingFiles = false,
    String codingWorkspace = '',
  }) async {
    final body = <String, dynamic>{
      'bot': botSlug,
      'prompt': prompt,
      if (sessionId != null && sessionId.trim().isNotEmpty)
        'session_id': sessionId.trim(),
      if (model.trim().isNotEmpty && model.trim() != 'auto')
        'model': model.trim(),
      if (thinking.trim().isNotEmpty) 'thinking': thinking.trim(),
      'dry_run': dryRun,
      'require_confirm': requireConfirm || codingFiles,
      if (codingFiles) 'coding_files': true,
      if (codingFiles && codingWorkspace.trim().isNotEmpty)
        'coding_workspace': codingWorkspace.trim(),
    };

    final res = await _authedRequest(
      'POST',
      '/api/ui/tasks',
      body: body,
      includeMutationHeaders: true,
    );
    final taskRaw = res['task'] ?? res['run'];
    if (taskRaw is Map<String, dynamic>) {
      return TaskItem.fromJson(taskRaw);
    }
    if (res.containsKey('id') && res.containsKey('state')) {
      return TaskItem.fromJson(res);
    }
    return null;
  }

  Future<void> confirmTask(int id, int choiceIndex) async {
    await _authedRequest(
      'POST',
      '/api/ui/tasks/$id/confirm',
      body: {'choice_index': choiceIndex},
      includeMutationHeaders: true,
    );
  }

  Future<void> cancelTask(int id) async {
    await _authedRequest(
      'POST',
      '/api/ui/tasks/$id/cancel',
      body: const {},
      includeMutationHeaders: true,
    );
  }

  Future<void> postRoom(String roomId, String text) async {
    final encodedRoom = Uri.encodeComponent(roomId);
    await _authedRequest(
      'POST',
      '/api/ui/rooms/$encodedRoom/post',
      body: {'text': text},
      includeMutationHeaders: true,
    );
  }

  Future<RoutePreviewResult> routePreview(String text) async {
    final res = await _authedRequest(
      'POST',
      '/api/ui/team/route-preview',
      body: {'text': text},
      includeMutationHeaders: true,
    );
    return RoutePreviewResult.fromJson(res);
  }

  Future<void> setJevMode(String mode) async {
    await _authedRequest(
      'POST',
      '/api/ui/evolve/jev/mode',
      body: {'mode': mode},
      includeMutationHeaders: true,
    );
  }

  /// Fetches hosting configuration and paired devices from `GET /api/ui/hosting`.
  Future<Map<String, dynamic>> fetchHostingStatus() =>
      _authedRequest('GET', '/api/ui/hosting');

  /// Requests a 5-minute single-use pairing code and QR matrix from the host.
  Future<PairOffer> createPairOffer({
    HostOsKind? hostOs,
    String? hostName,
  }) async {
    final res = await _authedRequest(
      'POST',
      '/api/ui/hosting/pair-code',
      body: const {},
      includeMutationHeaders: true,
    );
    final code = (res['code'] ?? '').toString().trim();
    final url = (res['url'] ?? '').toString().trim();
    final effectiveBase = url.isNotEmpty
        ? normalizeBaseUrl(url)
        : (_baseUrl ?? '');
    final rawQr = res['qr'];
    final qrRows = rawQr is List
        ? rawQr.map((e) => e.toString()).toList(growable: false)
        : const <String>[];
    final rawExp = res['expires_in_secs'];
    final expiresInSecs = rawExp is int
        ? rawExp
        : (rawExp is num ? rawExp.toInt() : 300);
    return PairOffer(
      code: code,
      url: url,
      jeobtsUri: buildJeobtsPairUri(
        baseUrl: effectiveBase,
        code: code,
        name: hostName,
        os: hostOs,
      ),
      qrRows: qrRows,
      expiresAt: (res['expires_at'] ?? '').toString(),
      expiresInSecs: expiresInSecs,
      isPublic: res['is_public'] == true,
    );
  }

  /// Revokes a paired device session by ID.
  Future<void> revokeDevice(String deviceId) async {
    final encodedId = Uri.encodeComponent(deviceId.trim());
    await _authedRequest(
      'POST',
      '/api/ui/hosting/devices/$encodedId/revoke',
      body: const {},
      includeMutationHeaders: true,
    );
  }

  /// Signs out from the host (best-effort) and wipes all in-memory credentials.
  Future<void> logout() async {
    final prevBase = _baseUrl;
    final prevCookieName = _cookieName;
    final prevCookieValue = _cookieValue;
    final prevCsrf = _csrfToken;
    _stopSse();
    _clearSession();
    if (prevBase != null &&
        prevCookieName != null &&
        prevCookieValue != null &&
        prevCookieValue.isNotEmpty &&
        !_disposed) {
      try {
        await _sendJson(
          'POST',
          prevBase,
          '/api/ui/logout',
          body: const {},
          includeAuth: true,
          includeMutationHeaders: true,
          cookieNameOverride: prevCookieName,
          cookieValueOverride: prevCookieValue,
          csrfOverride: prevCsrf,
        );
      } catch (_) {
        // Local session state is already cleared even if host is unreachable.
      }
    }
  }

  /// Opens a Server-Sent Events stream to `GET /api/ui/events` with automatic
  /// exponential backoff reconnect while active.
  Stream<SseEvent> connectSse() {
    _stopSse();
    final controller = StreamController<SseEvent>(
      onCancel: _stopSse,
    );
    _sseController = controller;
    _sseActive = true;
    _sseRetryAttempt = 0;

    if (!_disposed && hasSession) {
      _runSseLoop();
    } else if (!hasSession) {
      controller.addError(
        const JeoApiException(401, 'no_session', 'Not connected to a host.'),
      );
      _stopSse();
    }
    return controller.stream;
  }

  /// Cancels any active SSE stream and closes the underlying HTTP client.
  void dispose() {
    if (_disposed) return;
    _disposed = true;
    _stopSse();
    _client.close(force: true);
  }

  void _clearSession() {
    _baseUrl = null;
    _cookieName = null;
    _cookieValue = null;
    _csrfToken = null;
  }

  void _stopSse() {
    _sseActive = false;
    _sseReconnectTimer?.cancel();
    _sseReconnectTimer = null;
    try {
      _activeSseRequest?.abort();
    } catch (_) {
      // Request may already be closed.
    }
    _activeSseRequest = null;
    final controller = _sseController;
    _sseController = null;
    if (controller != null && !controller.isClosed) {
      controller.close();
    }
  }

  void _scheduleSseReconnect() {
    if (!_sseActive || _disposed || !hasSession) return;
    _sseReconnectTimer?.cancel();
    final exponent = _sseRetryAttempt.clamp(0, 5);
    final delaySec = min(_maxSseBackoffSeconds, 1 << exponent);
    _sseRetryAttempt++;
    _sseReconnectTimer = Timer(Duration(seconds: delaySec), () {
      if (!_sseActive || _disposed || !hasSession) return;
      _runSseLoop();
    });
  }

  Future<void> _runSseLoop() async {
    final base = _baseUrl;
    final controller = _sseController;
    if (!_sseActive || _disposed || base == null || controller == null) {
      return;
    }

    try {
      final uri = _buildUri(base, '/api/ui/events');
      final req = await _client.openUrl('GET', uri).timeout(_requestTimeout);
      _activeSseRequest = req;
      req.headers.set(HttpHeaders.acceptHeader, 'text/event-stream');
      req.headers.set(HttpHeaders.cacheControlHeader, 'no-cache');
      if (_cookieName != null && _cookieValue != null) {
        req.headers.set(HttpHeaders.cookieHeader, '$_cookieName=$_cookieValue');
      }

      final res = await req.close().timeout(_requestTimeout);
      if (!_sseActive || _disposed) {
        await res.drain<void>();
        return;
      }

      if (res.statusCode == HttpStatus.unauthorized ||
          res.statusCode == HttpStatus.forbidden) {
        controller.addError(
          JeoApiException(
            res.statusCode,
            'sse_unauthorized',
            'Session expired or unauthorized.',
          ),
        );
        await res.drain<void>();
        _stopSse();
        return;
      }

      if (res.statusCode < 200 || res.statusCode >= 300) {
        await res.drain<void>();
        throw JeoApiException(
          res.statusCode,
          'sse_http_error',
          'Event stream returned HTTP ${res.statusCode}.',
        );
      }

      _sseRetryAttempt = 0;

      String currentEvent = 'message';
      final dataLines = <String>[];

      void flushFrame() {
        if (dataLines.isEmpty || controller.isClosed) {
          currentEvent = 'message';
          dataLines.clear();
          return;
        }
        final rawData = dataLines.join('\n');
        dataLines.clear();
        final eventName = currentEvent.isEmpty ? 'message' : currentEvent;
        currentEvent = 'message';

        Map<String, dynamic> payload;
        try {
          final decoded = jsonDecode(rawData);
          if (decoded is Map<String, dynamic>) {
            payload = decoded;
          } else {
            payload = {'value': decoded};
          }
        } catch (_) {
          payload = {'raw': rawData};
        }
        controller.add(SseEvent(event: eventName, data: payload));
      }

      final lineStream = utf8.decoder
          .bind(res)
          .transform(const LineSplitter());
      await for (final line in lineStream) {
        if (!_sseActive || _disposed) break;
        if (line.isEmpty) {
          flushFrame();
        } else if (line.startsWith(':')) {
          // Heartbeat comment.
          continue;
        } else if (line.startsWith('event:')) {
          currentEvent = line.substring(6).trim();
        } else if (line.startsWith('data:')) {
          var chunk = line.substring(5);
          if (chunk.startsWith(' ')) chunk = chunk.substring(1);
          dataLines.add(chunk);
        }
      }
      if (dataLines.isNotEmpty) {
        flushFrame();
      }
    } catch (err) {
      if (_sseActive && !_disposed && !controller.isClosed) {
        controller.addError(
          err is JeoApiException
              ? err
              : JeoApiException(0, 'sse_disconnected', err.toString()),
        );
      }
    } finally {
      _activeSseRequest = null;
    }

    _scheduleSseReconnect();
  }

  Future<Map<String, dynamic>> _authedRequest(
    String method,
    String path, {
    Map<String, String>? query,
    Map<String, dynamic>? body,
    bool includeMutationHeaders = false,
  }) async {
    final base = _baseUrl;
    if (base == null || !hasSession) {
      throw const JeoApiException(
        401,
        'no_session',
        'Connect to a JeoBts host first.',
      );
    }
    final res = await _sendJson(
      method,
      base,
      path,
      query: query,
      body: body,
      includeAuth: true,
      includeMutationHeaders: includeMutationHeaders,
    );
    return res.body;
  }

  Future<_JsonResponse> _sendJson(
    String method,
    String baseUrl,
    String path, {
    Map<String, String>? query,
    Map<String, dynamic>? body,
    required bool includeAuth,
    required bool includeMutationHeaders,
    String? captureCookieName,
    String? cookieNameOverride,
    String? cookieValueOverride,
    String? csrfOverride,
  }) async {
    if (_disposed) {
      throw const JeoApiException(0, 'disposed', 'API client is disposed.');
    }

    final uri = _buildUri(baseUrl, path, query);
    try {
      final req = await _client.openUrl(method, uri).timeout(_requestTimeout);
      req.followRedirects = false;
      req.headers.set(HttpHeaders.acceptHeader, 'application/json');
      final effectiveCookieName = cookieNameOverride ?? _cookieName;
      final effectiveCookieValue = cookieValueOverride ?? _cookieValue;
      if (includeAuth &&
          effectiveCookieName != null &&
          effectiveCookieValue != null) {
        req.headers.set(
          HttpHeaders.cookieHeader,
          '$effectiveCookieName=$effectiveCookieValue',
        );
      }
      if (includeMutationHeaders) {
        final csrf = csrfOverride ?? _csrfToken;
        if (csrf != null && csrf.isNotEmpty) {
          req.headers.set('X-Jeo-Csrf-Token', csrf);
        }
        req.headers.set('X-Jeo-Once', _randomNonce());
      }
      if (body != null) {
        final encoded = utf8.encode(jsonEncode(body));
        req.headers.contentType = ContentType.json;
        req.contentLength = encoded.length;
        req.add(encoded);
      }

      final res = await req.close().timeout(_requestTimeout);
      final rawText = await utf8.decoder.bind(res).join().timeout(
            _requestTimeout,
          );
      final decoded = _decodeJsonMap(rawText);

      if (res.statusCode < 200 || res.statusCode >= 300) {
        final code = (decoded['error'] ?? 'http_${res.statusCode}').toString();
        final message = (decoded['message'] ??
                decoded['error'] ??
                'Request failed (${res.statusCode}).')
            .toString();
        throw JeoApiException(res.statusCode, code, message);
      }

      String? capturedName;
      String? capturedValue;
      if (captureCookieName != null) {
        final found = _extractCookie(res, captureCookieName);
        if (found != null) {
          capturedName = captureCookieName;
          capturedValue = found;
        }
      }

      return _JsonResponse(
        status: res.statusCode,
        body: decoded,
        cookieName: capturedName,
        cookieValue: capturedValue,
      );
    } on JeoApiException {
      rethrow;
    } on TimeoutException {
      throw const JeoApiException(
        0,
        'timeout',
        'Request timed out. Check that the JeoBts host is reachable.',
      );
    } on HandshakeException catch (e) {
      throw JeoApiException(
        0,
        'tls_error',
        'TLS handshake failed: ${e.message}',
      );
    } on SocketException catch (e) {
      throw JeoApiException(
        0,
        'network_error',
        'Could not reach host: ${e.message}',
      );
    } on HttpException catch (e) {
      throw JeoApiException(
        0,
        'http_error',
        e.message,
      );
    }
  }

  String _validateAndNormalize(String baseUrl) {
    final trimmed = baseUrl.trim();
    if (trimmed.isEmpty) {
      throw const JeoApiException(
        400,
        'invalid_url',
        'Enter a valid server URL.',
      );
    }
    final normalized = normalizeBaseUrl(trimmed);
    final uri = Uri.tryParse(normalized);
    if (uri != null &&
        uri.scheme.toLowerCase() == 'http' &&
        !isLoopbackUrl(normalized) &&
        !isPrivateNetworkUrl(normalized)) {
      throw const JeoApiException(
        0,
        'insecure_url',
        'Public hosts must use https:// (http:// is allowed only for loopback, private LAN, or Tailscale).',
      );
    }
    if (!isValidBaseUrl(trimmed)) {
      throw const JeoApiException(
        400,
        'invalid_url',
        'Enter a valid server URL.',
      );
    }
    return normalized;
  }

  Uri _buildUri(
    String baseUrl,
    String path, [
    Map<String, String>? query,
  ]) {
    final base = Uri.parse(baseUrl);
    final basePath = base.path.endsWith('/')
        ? base.path.substring(0, base.path.length - 1)
        : base.path;
    final cleanPath = path.startsWith('/') ? path : '/$path';
    return Uri(
      scheme: base.scheme,
      host: _stripIpv6Brackets(base.host),
      port: base.hasPort ? base.port : null,
      path: '$basePath$cleanPath',
      queryParameters: (query != null && query.isNotEmpty) ? query : null,
    );
  }

  String _randomNonce() {
    final bytes = List<int>.generate(16, (_) => _rng.nextInt(256));
    final sb = StringBuffer();
    for (final b in bytes) {
      sb.write(b.toRadixString(16).padLeft(2, '0'));
    }
    return sb.toString();
  }

  List<TaskItem> _parseTaskList(Map<String, dynamic> res) {
    final items = <TaskItem>[];
    final seenIds = <int>{};
    final rawTasks = res['tasks'];
    if (rawTasks is List) {
      for (final item in rawTasks) {
        if (item is Map<String, dynamic>) {
          final task = TaskItem.fromJson(item);
          if (task.id == 0 || seenIds.add(task.id)) {
            items.add(task);
          }
        }
      }
    }
    final rawRuns = res['runs'];
    if (rawRuns is List) {
      for (final item in rawRuns) {
        if (item is Map<String, dynamic>) {
          final run = TaskItem.fromJson(item);
          if (run.id != 0 && seenIds.add(run.id)) {
            items.add(run);
          }
        }
      }
    }
    return items;
  }

  static Map<String, dynamic> _decodeJsonMap(String rawText) {
    final trimmed = rawText.trim();
    if (trimmed.isEmpty) return const {};
    try {
      final decoded = jsonDecode(trimmed);
      if (decoded is Map<String, dynamic>) return decoded;
      return {'data': decoded};
    } catch (_) {
      return {'message': trimmed};
    }
  }

  static String? _extractCookie(HttpClientResponse res, String name) {
    for (final cookie in res.cookies) {
      if (cookie.name == name && cookie.value.isNotEmpty) {
        return cookie.value;
      }
    }
    final rawHeaders = res.headers[HttpHeaders.setCookieHeader];
    if (rawHeaders == null) return null;
    for (final header in rawHeaders) {
      final firstSegment = header.split(';').first.trim();
      final eq = firstSegment.indexOf('=');
      if (eq <= 0) continue;
      final k = firstSegment.substring(0, eq).trim();
      final v = firstSegment.substring(eq + 1).trim();
      if (k == name && v.isNotEmpty) return v;
    }
    return null;
  }

  static String? _extractPairCodeFromFragment(String fragment) {
    if (fragment.isEmpty) return null;
    final clean = fragment.startsWith('?') ? fragment.substring(1) : fragment;
    return _extractParam(clean, const ['pair', 'code']);
  }

  static String? _extractPairCodeFromQuery(String query) {
    if (query.isEmpty) return null;
    return _extractParam(query, const ['pair', 'code']);
  }

  static String? _extractParam(String raw, List<String> keys) {
    for (final segment in raw.split('&')) {
      final eq = segment.indexOf('=');
      if (eq <= 0) continue;
      final key = segment.substring(0, eq).trim().toLowerCase();
      if (!keys.contains(key)) continue;
      final val = segment.substring(eq + 1).trim();
      if (val.isEmpty) continue;
      try {
        return Uri.decodeQueryComponent(val);
      } catch (_) {
        return val;
      }
    }
    return null;
  }

  static String _stripIpv6Brackets(String host) {
    if (host.startsWith('[') && host.endsWith(']') && host.length > 2) {
      return host.substring(1, host.length - 1);
    }
    return host;
  }

  static String _stripIpv6Zone(String host) {
    final pct = host.indexOf('%');
    if (pct > 0) return host.substring(0, pct);
    return host;
  }

  static List<int>? _parseIpv4Octets(String host) {
    final parts = host.split('.');
    if (parts.length != 4) return null;
    final octets = <int>[];
    for (final part in parts) {
      if (part.isEmpty || part.length > 3) return null;
      final value = int.tryParse(part);
      if (value == null || value < 0 || value > 255) return null;
      octets.add(value);
    }
    return octets;
  }

  static int? _parseIpv6FirstHextet(String host) {
    if (!host.contains(':')) return null;
    final parsed = InternetAddress.tryParse(host);
    if (parsed == null || parsed.type != InternetAddressType.IPv6) {
      return null;
    }
    final bytes = parsed.rawAddress;
    if (bytes.length != 16) return null;
    return (bytes[0] << 8) | bytes[1];
  }

  static bool _isTailscaleIpv6(String host) {
    if (!host.contains(':')) return false;
    final parsed = InternetAddress.tryParse(host);
    if (parsed == null || parsed.type != InternetAddressType.IPv6) {
      return false;
    }
    final b = parsed.rawAddress;
    // fd7a:115c:a1e0::/48
    return b.length == 16 &&
        b[0] == 0xfd &&
        b[1] == 0x7a &&
        b[2] == 0x11 &&
        b[3] == 0x5c &&
        b[4] == 0xa1 &&
        b[5] == 0xe0;
  }

  static bool _containsWhitespaceOrControl(String value) {
    for (final code in value.codeUnits) {
      if (code <= 0x20 || code == 0x7F) return true;
    }
    return false;
  }
}

class _JsonResponse {
  const _JsonResponse({
    required this.status,
    required this.body,
    this.cookieName,
    this.cookieValue,
  });

  final int status;
  final Map<String, dynamic> body;
  final String? cookieName;
  final String? cookieValue;
}
