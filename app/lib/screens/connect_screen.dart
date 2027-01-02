import 'package:flutter/material.dart';

import '../l10n/strings.dart';
import '../models/models.dart';
import '../services/jeobts_api.dart';
import '../state/app_controller.dart';
import '../theme/jeobts_theme.dart';
import '../widgets/bot_avatar.dart';

/// Responsive onboarding & server connection screen with Pair Device,
/// Local Host, and offline Demo Mode tabs.
class ConnectScreen extends StatefulWidget {
  const ConnectScreen({
    super.key,
    required this.controller,
    this.isModal = false,
  });

  final AppController controller;
  final bool isModal;

  /// Presents [ConnectScreen] as a centered dialog on wide screens and a
  /// full-screen modal route on compact mobile viewports.
  static Future<void> show(
    BuildContext context,
    AppController controller,
  ) async {
    final width = MediaQuery.sizeOf(context).width;
    if (width >= 680) {
      await showDialog<void>(
        context: context,
        barrierDismissible: true,
        builder: (dialogCtx) {
          return Dialog(
            backgroundColor: Colors.transparent,
            insetPadding: const EdgeInsets.all(24),
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 520, maxHeight: 740),
              child: ClipRRect(
                borderRadius: BorderRadius.circular(20),
                child: ConnectScreen(
                  controller: controller,
                  isModal: true,
                ),
              ),
            ),
          );
        },
      );
      return;
    }

    await Navigator.of(context).push<void>(
      MaterialPageRoute<void>(
        fullscreenDialog: true,
        builder: (_) => ConnectScreen(
          controller: controller,
          isModal: true,
        ),
      ),
    );
  }

  @override
  State<ConnectScreen> createState() => _ConnectScreenState();
}

class _ConnectScreenState extends State<ConnectScreen>
    with SingleTickerProviderStateMixin {
  late final TabController _tabController;

  // Pair device fields
  final TextEditingController _pairUrlCtrl = TextEditingController();
  final TextEditingController _pairCodeCtrl = TextEditingController();
  final TextEditingController _deviceLabelCtrl = TextEditingController();
  HostOsKind _selectedHostOs = HostOsKind.macos;
  String? _pairError;
  bool _pairLoading = false;

  // Local host fields
  final TextEditingController _localUrlCtrl =
      TextEditingController(text: 'http://127.0.0.1:4789');
  final TextEditingController _localTokenCtrl = TextEditingController();
  bool _obscureToken = true;
  String? _localError;
  bool _localLoading = false;

  bool _suppressAutoSplit = false;

  static const List<String> _starterBotIds = [
    'jeo',
    'nubi',
    'dalkak',
    'kkom',
    'tok',
    'jaekkak',
    'memo',
    'pixel',
  ];

  @override
  void initState() {
    super.initState();
    final initialTab = switch (widget.controller.connection.mode) {
      ConnectionMode.pairedDevice => 0,
      ConnectionMode.localToken => 1,
      ConnectionMode.demo => 0,
    };
    _tabController = TabController(
      length: 3,
      vsync: this,
      initialIndex: initialTab,
    );
    _tabController.addListener(() {
      if (mounted) setState(() {});
    });
    if (widget.controller.connection.isLocal &&
        widget.controller.connection.baseUrl.isNotEmpty) {
      _localUrlCtrl.text = widget.controller.connection.baseUrl;
    }
  }

  @override
  void dispose() {
    _tabController.dispose();
    _pairUrlCtrl.dispose();
    _pairCodeCtrl.dispose();
    _deviceLabelCtrl.dispose();
    _localUrlCtrl.dispose();
    _localTokenCtrl.dispose();
    super.dispose();
  }

  void _onPairUrlChanged(String raw) {
    if (_suppressAutoSplit) return;
    final lower = raw.toLowerCase();
    if (!lower.startsWith('jeobts://') &&
        !raw.contains('#pair=') &&
        !raw.contains('pair=')) {
      if (_pairError != null) setState(() => _pairError = null);
      return;
    }
    final parsed = JeoBtsApi.parsePairingInput(raw);
    final code = parsed.code;
    if (parsed.baseUrl.isNotEmpty) {
      _suppressAutoSplit = true;
      _pairUrlCtrl.value = TextEditingValue(
        text: parsed.baseUrl,
        selection: TextSelection.collapsed(offset: parsed.baseUrl.length),
      );
      if (code != null && code.isNotEmpty) {
        _pairCodeCtrl.value = TextEditingValue(
          text: code,
          selection: TextSelection.collapsed(offset: code.length),
        );
      }
      if (parsed.hostName != null &&
          parsed.hostName!.isNotEmpty &&
          _deviceLabelCtrl.text.trim().isEmpty) {
        _deviceLabelCtrl.value = TextEditingValue(
          text: parsed.hostName!,
          selection: TextSelection.collapsed(offset: parsed.hostName!.length),
        );
      }
      if (parsed.hostOs != null && parsed.hostOs != HostOsKind.other) {
        _selectedHostOs = parsed.hostOs!;
      }
      _suppressAutoSplit = false;
      setState(() => _pairError = null);
    }
  }

  bool _isCleartextRemote(String url) {
    final trimmed = url.trim().toLowerCase();
    return trimmed.startsWith('http://') &&
        !JeoBtsApi.isLoopbackUrl(trimmed) &&
        !JeoBtsApi.isPrivateNetworkUrl(trimmed);
  }

  void _applySavedHost(SavedHostEnvironment host) {
    _suppressAutoSplit = true;
    _pairUrlCtrl.text = host.baseUrl;
    _localUrlCtrl.text = host.baseUrl;
    if (host.deviceLabel.isNotEmpty) {
      _deviceLabelCtrl.text = host.deviceLabel;
    } else if (host.name.isNotEmpty && _deviceLabelCtrl.text.trim().isEmpty) {
      _deviceLabelCtrl.text = host.name;
    }
    if (host.osKind != HostOsKind.other) {
      _selectedHostOs = host.osKind;
    }
    _suppressAutoSplit = false;
    setState(() {
      _pairError = null;
      _localError = null;
    });
  }

  Future<void> _submitPair() async {
    final s = widget.controller.strings;
    final rawUrl = _pairUrlCtrl.text.trim();
    var code = _pairCodeCtrl.text.trim();

    if (rawUrl.toLowerCase().startsWith('jeobts://') ||
        rawUrl.contains('#pair=') ||
        rawUrl.contains('pair=')) {
      final parsed = JeoBtsApi.parsePairingInput(rawUrl);
      if (parsed.baseUrl.isNotEmpty) {
        _pairUrlCtrl.text = parsed.baseUrl;
      }
      final parsedCode = parsed.code;
      if (code.isEmpty && parsedCode != null && parsedCode.isNotEmpty) {
        code = parsedCode;
        _pairCodeCtrl.text = code;
      }
      if (parsed.hostOs != null && parsed.hostOs != HostOsKind.other) {
        _selectedHostOs = parsed.hostOs!;
      }
      if (parsed.hostName != null &&
          parsed.hostName!.isNotEmpty &&
          _deviceLabelCtrl.text.trim().isEmpty) {
        _deviceLabelCtrl.text = parsed.hostName!;
      }
    }

    final url = _pairUrlCtrl.text.trim();
    if (url.isEmpty || !JeoBtsApi.isValidBaseUrl(url)) {
      setState(() {
        _pairError = _isCleartextRemote(url)
            ? s.errCleartextRemote
            : s.errInvalidUrl;
      });
      return;
    }
    if (code.isEmpty) {
      setState(() => _pairError = s.errMissingCode);
      return;
    }

    setState(() {
      _pairError = null;
      _pairLoading = true;
    });
    final err = await widget.controller.pairDevice(
      urlOrLink: url,
      code: code,
      label: _deviceLabelCtrl.text.trim(),
      hostOs: _selectedHostOs,
    );
    if (!mounted) return;
    setState(() => _pairLoading = false);

    if (err != null) {
      setState(() => _pairError = err);
      return;
    }
    if (widget.isModal && Navigator.of(context).canPop()) {
      Navigator.of(context).pop();
    }
  }

  Future<void> _submitLocal() async {
    final s = widget.controller.strings;
    final url = _localUrlCtrl.text.trim();
    final token = _localTokenCtrl.text.trim();

    if (url.isEmpty || !JeoBtsApi.isValidBaseUrl(url)) {
      setState(() {
        _localError = _isCleartextRemote(url)
            ? s.errCleartextRemote
            : s.errInvalidUrl;
      });
      return;
    }
    if (token.isEmpty) {
      setState(() => _localError = s.errMissingToken);
      return;
    }

    setState(() {
      _localError = null;
      _localLoading = true;
    });
    final err = await widget.controller.connectLocal(
      baseUrl: url,
      token: token,
      hostOs: _selectedHostOs,
    );
    if (!mounted) return;
    setState(() => _localLoading = false);

    if (err != null) {
      setState(() => _localError = err);
      return;
    }
    if (widget.isModal && Navigator.of(context).canPop()) {
      Navigator.of(context).pop();
    }
  }

  void _openDemo() {
    widget.controller.enterDemoMode();
    if (widget.isModal && Navigator.of(context).canPop()) {
      Navigator.of(context).pop();
    }
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.controller,
      builder: (context, _) {
        final s = widget.controller.strings;
        final palette = context.palette;
        final heroAsset = _tabController.index == 0
            ? 'assets/art/phone.webp'
            : 'assets/art/hello.webp';

        return Scaffold(
          backgroundColor: palette.bg,
          appBar: widget.isModal
              ? AppBar(
                  title: Text(s.connectTitle),
                  backgroundColor: palette.surface,
                  automaticallyImplyLeading: false,
                  actions: [
                    IconButton(
                      tooltip: s.closeLabel(),
                      onPressed: () => Navigator.of(context).maybePop(),
                      icon: const Icon(Icons.close_rounded),
                    ),
                  ],
                  bottom: PreferredSize(
                    preferredSize: const Size.fromHeight(1),
                    child: Divider(color: palette.border, height: 1),
                  ),
                )
              : null,
          body: SafeArea(
            child: Center(
              child: SingleChildScrollView(
                padding: EdgeInsets.symmetric(
                  horizontal: widget.isModal ? 18 : 20,
                  vertical: widget.isModal ? 18 : 28,
                ),
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 468),
                  child: Container(
                    padding: EdgeInsets.all(widget.isModal ? 18 : 24),
                    decoration: BoxDecoration(
                      color: palette.surface,
                      borderRadius: BorderRadius.circular(18),
                      border: Border.all(color: palette.border),
                    ),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        // Brand + artwork header
                        Row(
                          crossAxisAlignment: CrossAxisAlignment.center,
                          children: [
                            Container(
                              width: 72,
                              height: 72,
                              padding: const EdgeInsets.all(6),
                              decoration: BoxDecoration(
                                color: palette.jeoPeach.withValues(alpha: 0.55),
                                borderRadius: BorderRadius.circular(16),
                                border: Border.all(color: palette.border),
                              ),
                              child: Image.asset(
                                heroAsset,
                                fit: BoxFit.contain,
                                errorBuilder: (_, __, ___) => ClipRRect(
                                  borderRadius: BorderRadius.circular(10),
                                  child: Image.asset(
                                    'assets/icons/icon-512.png',
                                    fit: BoxFit.cover,
                                  ),
                                ),
                              ),
                            ),
                            const SizedBox(width: 14),
                            Expanded(
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    s.connectTitle,
                                    style: TextStyle(
                                      fontSize: 20,
                                      fontWeight: FontWeight.w800,
                                      color: palette.text,
                                      letterSpacing: -0.3,
                                    ),
                                  ),
                                  const SizedBox(height: 4),
                                  Text(
                                    s.connectSubtitle,
                                    style: TextStyle(
                                      fontSize: 12.5,
                                      height: 1.4,
                                      color: palette.textMuted,
                                    ),
                                  ),
                                ],
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: 20),

                        // Pill tab switcher
                        Container(
                          padding: const EdgeInsets.all(4),
                          decoration: BoxDecoration(
                            color: palette.bg,
                            borderRadius: BorderRadius.circular(12),
                            border: Border.all(color: palette.border),
                          ),
                          child: TabBar(
                            controller: _tabController,
                            dividerColor: Colors.transparent,
                            indicatorSize: TabBarIndicatorSize.tab,
                            indicator: BoxDecoration(
                              color: palette.surface,
                              borderRadius: BorderRadius.circular(9),
                              border: Border.all(color: palette.border),
                            ),
                            labelColor: palette.text,
                            unselectedLabelColor: palette.textMuted,
                            labelStyle: const TextStyle(
                              fontSize: 12.5,
                              fontWeight: FontWeight.w700,
                            ),
                            unselectedLabelStyle: const TextStyle(
                              fontSize: 12.5,
                              fontWeight: FontWeight.w500,
                            ),
                            tabs: [
                              Tab(height: 36, text: s.tabPair),
                              Tab(height: 36, text: s.tabLocal),
                              Tab(height: 36, text: s.tabDemo),
                            ],
                          ),
                        ),
                        const SizedBox(height: 20),

                        // Tab body
                        if (_tabController.index == 0)
                          _buildPairTab(palette, s)
                        else if (_tabController.index == 1)
                          _buildLocalTab(palette, s)
                        else
                          _buildDemoTab(palette, s),
                      ],
                    ),
                  ),
                ),
              ),
            ),
          ),
        );
      },
    );
  }

  Widget _buildSavedHostsSection(JeoPalette palette, AppStrings s) {
    final hosts = widget.controller.savedHosts;
    if (hosts.isEmpty) return const SizedBox.shrink();

    return Padding(
      padding: const EdgeInsets.only(bottom: 14),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            s.savedHostsTitle,
            style: TextStyle(
              fontSize: 12,
              fontWeight: FontWeight.w700,
              color: palette.textSecondary,
            ),
          ),
          const SizedBox(height: 6),
          for (var i = 0; i < hosts.length; i++) ...[
            _SavedHostTile(
              host: hosts[i],
              palette: palette,
              removeTooltip: s.removeHostTooltip,
              onTap: () => _applySavedHost(hosts[i]),
              onDelete: () => widget.controller.removeSavedHost(hosts[i].id),
            ),
            if (i < hosts.length - 1) const SizedBox(height: 6),
          ],
        ],
      ),
    );
  }

  Widget _buildPairTab(JeoPalette palette, AppStrings s) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        _buildSavedHostsSection(palette, s),
        TextField(
          controller: _pairUrlCtrl,
          onChanged: _onPairUrlChanged,
          keyboardType: TextInputType.url,
          autocorrect: false,
          decoration: InputDecoration(
            labelText: s.hostUrlLabel,
            hintText: s.hostUrlHint,
            prefixIcon: const Icon(Icons.link_rounded, size: 19),
          ),
        ),
        const SizedBox(height: 12),
        TextField(
          controller: _pairCodeCtrl,
          autocorrect: false,
          textCapitalization: TextCapitalization.characters,
          decoration: InputDecoration(
            labelText: s.pairCodeLabel,
            hintText: s.pairCodeHint,
            prefixIcon: const Icon(Icons.pin_outlined, size: 19),
          ),
        ),
        const SizedBox(height: 12),
        TextField(
          controller: _deviceLabelCtrl,
          decoration: InputDecoration(
            labelText: s.deviceLabelField,
            hintText: s.deviceLabelHint,
            prefixIcon: const Icon(Icons.devices_rounded, size: 19),
          ),
        ),
        const SizedBox(height: 12),
        Text(
          s.hostOsLabel,
          style: TextStyle(
            fontSize: 12,
            fontWeight: FontWeight.w600,
            color: palette.textSecondary,
          ),
        ),
        const SizedBox(height: 6),
        Wrap(
          spacing: 8,
          runSpacing: 6,
          children: [
            for (final os in const [
              HostOsKind.macos,
              HostOsKind.windows,
              HostOsKind.linux,
            ])
              ChoiceChip(
                label: Text(os.displayLabel),
                selected: _selectedHostOs == os,
                onSelected: (_) => setState(() => _selectedHostOs = os),
                avatar: Icon(
                  switch (os) {
                    HostOsKind.macos => Icons.laptop_mac_rounded,
                    HostOsKind.windows => Icons.desktop_windows_rounded,
                    HostOsKind.linux => Icons.terminal_rounded,
                    HostOsKind.other => Icons.computer_rounded,
                  },
                  size: 16,
                ),
              ),
          ],
        ),
        const SizedBox(height: 10),
        Text(
          s.pairHelp,
          style: TextStyle(
            fontSize: 12,
            height: 1.4,
            color: palette.textMuted,
          ),
        ),
        if (_pairError != null) ...[
          const SizedBox(height: 12),
          _ErrorCallout(message: _pairError!),
        ],
        const SizedBox(height: 16),
        FilledButton.icon(
          onPressed: _pairLoading ? null : _submitPair,
          icon: _pairLoading
              ? const SizedBox(
                  width: 16,
                  height: 16,
                  child: CircularProgressIndicator(
                    strokeWidth: 2,
                    color: Colors.white,
                  ),
                )
              : const Icon(Icons.phonelink_setup_rounded, size: 18),
          label: Text(
            s.pairSubmit,
            style: const TextStyle(fontWeight: FontWeight.w700),
          ),
        ),
      ],
    );
  }

  Widget _buildLocalTab(JeoPalette palette, AppStrings s) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        _buildSavedHostsSection(palette, s),
        TextField(
          controller: _localUrlCtrl,
          keyboardType: TextInputType.url,
          autocorrect: false,
          decoration: InputDecoration(
            labelText: s.localUrlLabel,
            hintText: 'http://127.0.0.1:4789',
            prefixIcon: const Icon(Icons.computer_rounded, size: 19),
          ),
        ),
        const SizedBox(height: 12),
        TextField(
          controller: _localTokenCtrl,
          obscureText: _obscureToken,
          autocorrect: false,
          decoration: InputDecoration(
            labelText: s.localTokenLabel,
            hintText: s.localTokenHint,
            prefixIcon: const Icon(Icons.key_rounded, size: 19),
            suffixIcon: IconButton(
              onPressed: () => setState(() => _obscureToken = !_obscureToken),
              icon: Icon(
                _obscureToken
                    ? Icons.visibility_outlined
                    : Icons.visibility_off_outlined,
                size: 19,
              ),
            ),
          ),
        ),
        const SizedBox(height: 12),
        Container(
          padding: const EdgeInsets.symmetric(horizontal: 11, vertical: 9),
          decoration: BoxDecoration(
            color: palette.okSoft,
            borderRadius: BorderRadius.circular(10),
            border: Border.all(color: palette.ok.withValues(alpha: 0.25)),
          ),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Icon(Icons.lock_outline_rounded, size: 16, color: palette.ok),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  s.localNote,
                  style: TextStyle(
                    fontSize: 12,
                    height: 1.35,
                    color: palette.ok,
                    fontWeight: FontWeight.w500,
                  ),
                ),
              ),
            ],
          ),
        ),
        if (_localError != null) ...[
          const SizedBox(height: 12),
          _ErrorCallout(message: _localError!),
        ],
        const SizedBox(height: 16),
        FilledButton.icon(
          onPressed: _localLoading ? null : _submitLocal,
          icon: _localLoading
              ? const SizedBox(
                  width: 16,
                  height: 16,
                  child: CircularProgressIndicator(
                    strokeWidth: 2,
                    color: Colors.white,
                  ),
                )
              : const Icon(Icons.login_rounded, size: 18),
          label: Text(
            s.localSubmit,
            style: const TextStyle(fontWeight: FontWeight.w700),
          ),
        ),
      ],
    );
  }

  Widget _buildDemoTab(JeoPalette palette, AppStrings s) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          padding: const EdgeInsets.all(16),
          decoration: BoxDecoration(
            color: palette.surface2,
            borderRadius: BorderRadius.circular(14),
            border: Border.all(color: palette.border),
          ),
          child: Column(
            children: [
              ClipRRect(
                borderRadius: BorderRadius.circular(14),
                child: Image.asset(
                  'assets/art/hello.webp',
                  height: 126,
                  fit: BoxFit.contain,
                  errorBuilder: (_, __, ___) => Icon(
                    Icons.auto_awesome_rounded,
                    size: 48,
                    color: palette.accent,
                  ),
                ),
              ),
              const SizedBox(height: 12),
              Text(
                s.demoTitle,
                style: TextStyle(
                  fontSize: 16,
                  fontWeight: FontWeight.w700,
                  color: palette.text,
                ),
              ),
              const SizedBox(height: 6),
              Text(
                s.demoDescription,
                textAlign: TextAlign.center,
                style: TextStyle(
                  fontSize: 12.5,
                  height: 1.45,
                  color: palette.textSecondary,
                ),
              ),
              const SizedBox(height: 14),
              Wrap(
                alignment: WrapAlignment.center,
                spacing: 6,
                runSpacing: 6,
                children: _starterBotIds.map((id) {
                  return BotAvatar(
                    avatarId: id,
                    label: id,
                    size: 32,
                  );
                }).toList(),
              ),
            ],
          ),
        ),
        const SizedBox(height: 16),
        FilledButton.icon(
          onPressed: _openDemo,
          icon: const Icon(Icons.explore_outlined, size: 18),
          label: Text(
            s.demoSubmit,
            style: const TextStyle(fontWeight: FontWeight.w700),
          ),
        ),
      ],
    );
  }
}

class _SavedHostTile extends StatelessWidget {
  const _SavedHostTile({
    required this.host,
    required this.palette,
    required this.removeTooltip,
    required this.onTap,
    required this.onDelete,
  });

  final SavedHostEnvironment host;
  final JeoPalette palette;
  final String removeTooltip;
  final VoidCallback onTap;
  final VoidCallback onDelete;

  @override
  Widget build(BuildContext context) {
    final osIcon = switch (host.osKind) {
      HostOsKind.macos => Icons.laptop_mac_rounded,
      HostOsKind.windows => Icons.desktop_windows_rounded,
      HostOsKind.linux => Icons.terminal_rounded,
      HostOsKind.other => Icons.computer_rounded,
    };
    return Material(
      color: palette.surface2,
      borderRadius: BorderRadius.circular(10),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(10),
        child: Container(
          padding: const EdgeInsets.fromLTRB(10, 7, 4, 7),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(10),
            border: Border.all(color: palette.border),
          ),
          child: Row(
            children: [
              Icon(osIcon, size: 18, color: palette.accent),
              const SizedBox(width: 9),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Row(
                      children: [
                        Flexible(
                          child: Text(
                            host.name.isNotEmpty ? host.name : host.baseUrl,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: TextStyle(
                              fontSize: 12.5,
                              fontWeight: FontWeight.w700,
                              color: palette.text,
                            ),
                          ),
                        ),
                        const SizedBox(width: 6),
                        Container(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 6,
                            vertical: 1.5,
                          ),
                          decoration: BoxDecoration(
                            color: palette.accentSoft,
                            borderRadius: BorderRadius.circular(999),
                          ),
                          child: Text(
                            host.transport.displayLabel,
                            style: TextStyle(
                              fontSize: 10,
                              fontWeight: FontWeight.w700,
                              color: palette.accent,
                            ),
                          ),
                        ),
                      ],
                    ),
                    Text(
                      host.baseUrl,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        fontSize: 11,
                        fontFamily: 'monospace',
                        color: palette.textMuted,
                      ),
                    ),
                  ],
                ),
              ),
              IconButton(
                tooltip: removeTooltip,
                visualDensity: VisualDensity.compact,
                constraints: const BoxConstraints(minWidth: 30, minHeight: 30),
                padding: EdgeInsets.zero,
                onPressed: onDelete,
                icon: Icon(
                  Icons.close_rounded,
                  size: 16,
                  color: palette.textMuted,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _ErrorCallout extends StatelessWidget {
  const _ErrorCallout({required this.message});

  final String message;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 11, vertical: 9),
      decoration: BoxDecoration(
        color: palette.errSoft,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: palette.err.withValues(alpha: 0.35)),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Icon(Icons.error_outline_rounded, size: 16, color: palette.err),
          const SizedBox(width: 8),
          Expanded(
            child: Text(
              message,
              style: TextStyle(
                fontSize: 12,
                height: 1.35,
                color: palette.err,
                fontWeight: FontWeight.w500,
              ),
            ),
          ),
        ],
      ),
    );
  }
}
