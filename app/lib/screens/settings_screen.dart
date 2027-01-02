import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';

import '../l10n/strings.dart';
import '../models/models.dart';
import '../state/app_controller.dart';
import '../theme/jeobts_theme.dart';
import '../theme/viewport_profile.dart';
import '../widgets/mobile_link_panel.dart';
import 'connect_screen.dart';

/// Host connection, AI account readiness, appearance/language preferences,
/// and local-first safety summary.
class SettingsScreen extends StatelessWidget {
  const SettingsScreen({super.key, required this.controller});

  final AppController controller;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final s = controller.strings;
        final p = context.palette;
        final compact = controller.compactDensity;
        final pad = compact ? 12.0 : 16.0;
        final gap = compact ? 12.0 : 16.0;

        return SafeArea(
          bottom: false,
          child: Align(
            alignment: Alignment.topCenter,
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 820),
              child: ListView(
                padding: EdgeInsets.fromLTRB(pad, pad, pad, pad + 24),
                children: [
                  Text(
                    s.navSettings,
                    style: TextStyle(
                      fontSize: compact ? 20 : 22,
                      fontWeight: FontWeight.w800,
                      letterSpacing: -0.4,
                      color: p.text,
                    ),
                  ),
                  SizedBox(height: gap),
                  _buildConnectionCard(context, s, p, compact),
                  SizedBox(height: gap),
                  MobileLinkPanel(controller: controller),
                  SizedBox(height: gap),
                  _buildProvidersCard(s, p, compact),
                  SizedBox(height: gap),
                  _buildAppearanceCard(s, p, compact),
                  SizedBox(height: gap),
                  _buildAboutCard(s, p, compact),
                ],
              ),
            ),
          ),
        );
      },
    );
  }

  Widget _buildConnectionCard(
    BuildContext context,
    AppStrings s,
    JeoPalette p,
    bool compact,
  ) {
    final conn = controller.connection;
    final (String modeLabel, Color modeFg, Color modeBg) = switch (conn.mode) {
      ConnectionMode.demo => (s.modeDemo, p.warn, p.warnSoft),
      ConnectionMode.localToken => (s.modeLocal, p.ok, p.okSoft),
      ConnectionMode.pairedDevice => (s.modePaired, p.accent, p.accentSoft),
    };

    final sessionLabel = switch (conn.mode) {
      ConnectionMode.demo => s.demoSession,
      ConnectionMode.localToken => s.ownerSession,
      ConnectionMode.pairedDevice => conn.deviceLabel.isNotEmpty
          ? '${s.pairedSession} · ${conn.deviceLabel}'
          : s.pairedSession,
    };

    return _SettingsCard(
      compact: compact,
      icon: Icons.dns_outlined,
      title: s.connectionCardTitle,
      trailing: _Pill(label: modeLabel, fg: modeFg, bg: modeBg),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Container(
                width: 8,
                height: 8,
                decoration: BoxDecoration(
                  shape: BoxShape.circle,
                  color: conn.connected ? p.ok : p.err,
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  sessionLabel,
                  style: TextStyle(
                    fontSize: 13.5,
                    fontWeight: FontWeight.w600,
                    color: p.text,
                  ),
                ),
              ),
            ],
          ),
          if (!conn.isDemo) ...[
            const SizedBox(height: 6),
            SelectableText(
              conn.baseUrl,
              style: TextStyle(
                fontSize: 12.5,
                fontFamily: 'monospace',
                color: p.textSecondary,
              ),
            ),
          ],
          if (conn.lastError != null && conn.lastError!.isNotEmpty) ...[
            const SizedBox(height: 8),
            Container(
              padding: const EdgeInsets.all(10),
              decoration: BoxDecoration(
                color: p.errSoft,
                borderRadius: BorderRadius.circular(8),
                border: Border.all(color: p.err.withValues(alpha: 0.3)),
              ),
              child: Text(
                conn.lastError!,
                style: TextStyle(fontSize: 12, color: p.err),
              ),
            ),
          ],
          SizedBox(height: compact ? 10 : 14),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              FilledButton.icon(
                onPressed: () => ConnectScreen.show(context, controller),
                icon: const Icon(Icons.link_rounded, size: 18),
                label: Text(s.switchServer),
              ),
              if (!conn.isDemo)
                OutlinedButton.icon(
                  onPressed: controller.signOut,
                  style: OutlinedButton.styleFrom(
                    foregroundColor: p.err,
                    side: BorderSide(color: p.err.withValues(alpha: 0.45)),
                  ),
                  icon: const Icon(Icons.logout_rounded, size: 17),
                  label: Text(s.signOut),
                ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _buildProvidersCard(AppStrings s, JeoPalette p, bool compact) {
    final providers = controller.providers;
    return _SettingsCard(
      compact: compact,
      icon: Icons.auto_awesome_outlined,
      title: s.aiAccountsTitle,
      subtitle: s.aiAccountsSubtitle,
      child: providers.isEmpty
          ? Text(
              s.providerNotReady,
              style: TextStyle(fontSize: 13, color: p.textMuted),
            )
          : Column(
              children: [
                for (var i = 0; i < providers.length; i++) ...[
                  _ProviderRow(
                    provider: providers[i],
                    strings: s,
                    compact: compact,
                  ),
                  if (i < providers.length - 1) const SizedBox(height: 8),
                ],
              ],
            ),
    );
  }

  Widget _buildAppearanceCard(AppStrings s, JeoPalette p, bool compact) {
    return _SettingsCard(
      compact: compact,
      icon: Icons.palette_outlined,
      title: s.appearanceTitle,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _SettingLabel(s.themeLabel),
          const SizedBox(height: 6),
          _OptionSelector<ThemeMode>(
            compact: compact,
            selected: controller.themeMode,
            onSelected: controller.setThemeMode,
            items: [
              _SelectorItem(
                key: const Key('theme_light'),
                value: ThemeMode.light,
                label: s.themeLight,
                icon: Icons.light_mode_outlined,
              ),
              _SelectorItem(
                key: const Key('theme_dark'),
                value: ThemeMode.dark,
                label: s.themeDark,
                icon: Icons.dark_mode_outlined,
              ),
              _SelectorItem(
                key: const Key('theme_system'),
                value: ThemeMode.system,
                label: s.themeSystem,
                icon: Icons.brightness_auto_outlined,
              ),
            ],
          ),
          SizedBox(height: compact ? 12 : 14),
          _SettingLabel(s.densityLabel),
          const SizedBox(height: 6),
          _OptionSelector<bool>(
            compact: compact,
            selected: controller.compactDensity,
            onSelected: controller.setCompactDensity,
            items: [
              _SelectorItem(
                key: const Key('density_roomy'),
                value: false,
                label: s.densityRoomy,
              ),
              _SelectorItem(
                key: const Key('density_compact'),
                value: true,
                label: s.densityCompact,
              ),
            ],
          ),
          SizedBox(height: compact ? 12 : 14),
          _SettingLabel(s.displayModeLabel),
          const SizedBox(height: 6),
          SegmentedButton<ViewportMode>(
            showSelectedIcon: false,
            segments: [
              ButtonSegment<ViewportMode>(
                value: ViewportMode.auto,
                label: Text(
                  s.viewportAuto,
                  key: const Key('viewport_auto'),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              ButtonSegment<ViewportMode>(
                value: ViewportMode.mobileLinked,
                label: Text(
                  s.viewportMobile,
                  key: const Key('viewport_mobile'),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              ButtonSegment<ViewportMode>(
                value: ViewportMode.desktop,
                label: Text(
                  s.viewportDesktop,
                  key: const Key('viewport_desktop'),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                ),
              ),
            ],
            selected: <ViewportMode>{controller.viewportMode},
            onSelectionChanged: (selection) {
              if (selection.isNotEmpty) {
                controller.setViewportMode(selection.first);
              }
            },
          ),
          SizedBox(height: compact ? 10 : 12),
          _SettingLabel(s.mobilePresetLabel),
          const SizedBox(height: 6),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: [
              for (final preset in MobileResolutionPreset.values)
                ChoiceChip(
                  key: Key('preset_${preset.name}'),
                  label: Text(
                    preset.label,
                    style: const TextStyle(fontSize: 12),
                  ),
                  selected: controller.mobilePreset == preset,
                  onSelected: (_) => controller.setMobilePreset(preset),
                ),
            ],
          ),
          SizedBox(height: compact ? 12 : 14),
          _SettingLabel(s.languageLabel),
          const SizedBox(height: 6),
          _OptionSelector<AppLang>(
            compact: compact,
            selected: controller.lang,
            onSelected: controller.setLang,
            items: const [
              _SelectorItem(
                key: Key('lang_ko'),
                value: AppLang.ko,
                label: '한국어',
              ),
              _SelectorItem(
                key: Key('lang_en'),
                value: AppLang.en,
                label: 'English',
              ),
            ],
          ),
        ],
      ),
    );
  }

  Widget _buildAboutCard(AppStrings s, JeoPalette p, bool compact) {
    return _SettingsCard(
      compact: compact,
      icon: Icons.shield_outlined,
      title: s.aboutTitle,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _InfoRow(label: s.versionLabel, value: '0.0.7+5'),
          const SizedBox(height: 6),
          _InfoRow(label: s.platformLabel, value: _platformName()),
          SizedBox(height: compact ? 10 : 12),
          Container(
            padding: const EdgeInsets.all(12),
            decoration: BoxDecoration(
              color: p.surface2,
              borderRadius: BorderRadius.circular(10),
              border: Border.all(color: p.border),
            ),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Icon(Icons.verified_user_outlined, size: 17, color: p.ok),
                const SizedBox(width: 8),
                Expanded(
                  child: Text(
                    s.safetyStatement,
                    style: TextStyle(
                      fontSize: 12.5,
                      height: 1.45,
                      color: p.textSecondary,
                    ),
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }

  static String _platformName() {
    if (kIsWeb) return 'web';
    return switch (defaultTargetPlatform) {
      TargetPlatform.macOS => 'macos',
      TargetPlatform.iOS => 'ios',
      TargetPlatform.android => 'android',
      TargetPlatform.windows => 'windows',
      TargetPlatform.linux => 'linux',
      TargetPlatform.fuchsia => 'fuchsia',
    };
  }
}

class _SettingsCard extends StatelessWidget {
  const _SettingsCard({
    required this.compact,
    required this.icon,
    required this.title,
    this.subtitle,
    this.trailing,
    required this.child,
  });

  final bool compact;
  final IconData icon;
  final String title;
  final String? subtitle;
  final Widget? trailing;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    return Container(
      padding: EdgeInsets.all(compact ? 12 : 16),
      decoration: BoxDecoration(
        color: p.surface,
        borderRadius: BorderRadius.circular(compact ? 10 : 14),
        border: Border.all(color: p.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Icon(icon, size: 18, color: p.accent),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  title,
                  style: TextStyle(
                    fontSize: 15,
                    fontWeight: FontWeight.w700,
                    color: p.text,
                  ),
                ),
              ),
              if (trailing != null) trailing!,
            ],
          ),
          if (subtitle != null && subtitle!.isNotEmpty) ...[
            const SizedBox(height: 4),
            Text(
              subtitle!,
              style: TextStyle(fontSize: 12.5, color: p.textMuted),
            ),
          ],
          SizedBox(height: compact ? 10 : 14),
          child,
        ],
      ),
    );
  }
}

class _ProviderRow extends StatelessWidget {
  const _ProviderRow({
    required this.provider,
    required this.strings,
    required this.compact,
  });

  final ProviderStatus provider;
  final AppStrings strings;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final kindLabel = switch (provider.kind.toLowerCase()) {
      'oauth' => 'OAuth',
      'api' => 'API',
      'local' => 'Local',
      _ => provider.kind.toUpperCase(),
    };

    return Container(
      padding: EdgeInsets.symmetric(
        horizontal: compact ? 10 : 12,
        vertical: compact ? 8 : 10,
      ),
      decoration: BoxDecoration(
        color: p.surface2,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: p.border),
      ),
      child: Row(
        children: [
          Container(
            width: 8,
            height: 8,
            decoration: BoxDecoration(
              shape: BoxShape.circle,
              color: provider.ready ? p.ok : p.textMuted,
            ),
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Wrap(
                  spacing: 6,
                  runSpacing: 4,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text(
                      provider.name,
                      style: TextStyle(
                        fontSize: 13.5,
                        fontWeight: FontWeight.w700,
                        color: p.text,
                      ),
                    ),
                    _Pill(
                      label: kindLabel,
                      fg: p.textSecondary,
                      bg: p.surface,
                    ),
                    if (provider.isDefault)
                      _Pill(
                        label: strings.providerDefault,
                        fg: p.accent,
                        bg: p.accentSoft,
                      ),
                  ],
                ),
                if (provider.defaultModel.isNotEmpty) ...[
                  const SizedBox(height: 2),
                  Text(
                    provider.defaultModel,
                    style: TextStyle(fontSize: 12, color: p.textMuted),
                    overflow: TextOverflow.ellipsis,
                  ),
                ],
              ],
            ),
          ),
          const SizedBox(width: 8),
          Text(
            provider.ready ? strings.providerReady : strings.providerNotReady,
            style: TextStyle(
              fontSize: 12,
              fontWeight: FontWeight.w600,
              color: provider.ready ? p.ok : p.textMuted,
            ),
          ),
        ],
      ),
    );
  }
}

class _SelectorItem<T> {
  const _SelectorItem({
    this.key,
    required this.value,
    required this.label,
    this.icon,
  });

  final Key? key;
  final T value;
  final String label;
  final IconData? icon;
}

class _OptionSelector<T> extends StatelessWidget {
  const _OptionSelector({
    required this.items,
    required this.selected,
    required this.onSelected,
    required this.compact,
  });

  final List<_SelectorItem<T>> items;
  final T selected;
  final ValueChanged<T> onSelected;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    return Container(
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: p.surface2,
        borderRadius: BorderRadius.circular(compact ? 8 : 10),
        border: Border.all(color: p.border),
      ),
      child: Row(
        children: [
          for (final item in items)
            Expanded(
              child: InkWell(
                key: item.key,
                borderRadius: BorderRadius.circular(compact ? 6 : 8),
                onTap: () => onSelected(item.value),
                child: AnimatedContainer(
                  duration: const Duration(milliseconds: 120),
                  padding: EdgeInsets.symmetric(
                    vertical: compact ? 7 : 9,
                    horizontal: 6,
                  ),
                  decoration: BoxDecoration(
                    color: item.value == selected
                        ? p.surface
                        : Colors.transparent,
                    borderRadius: BorderRadius.circular(compact ? 6 : 8),
                    border: item.value == selected
                        ? Border.all(color: p.accent.withValues(alpha: 0.45))
                        : null,
                  ),
                  child: Row(
                    mainAxisAlignment: MainAxisAlignment.center,
                    children: [
                      if (item.icon != null) ...[
                        Icon(
                          item.icon,
                          size: 15,
                          color: item.value == selected
                              ? p.accent
                              : p.textMuted,
                        ),
                        const SizedBox(width: 5),
                      ],
                      Flexible(
                        child: Text(
                          item.label,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            fontSize: 12.5,
                            fontWeight: item.value == selected
                                ? FontWeight.w700
                                : FontWeight.w500,
                            color: item.value == selected
                                ? p.accent
                                : p.textSecondary,
                          ),
                        ),
                      ),
                    ],
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _SettingLabel extends StatelessWidget {
  const _SettingLabel(this.text);

  final String text;

  @override
  Widget build(BuildContext context) {
    return Text(
      text,
      style: TextStyle(
        fontSize: 12.5,
        fontWeight: FontWeight.w600,
        color: context.palette.textSecondary,
      ),
    );
  }
}

class _InfoRow extends StatelessWidget {
  const _InfoRow({required this.label, required this.value});

  final String label;
  final String value;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    return Row(
      children: [
        Expanded(
          child: Text(
            label,
            style: TextStyle(fontSize: 13, color: p.textMuted),
          ),
        ),
        Text(
          value,
          style: TextStyle(
            fontSize: 13,
            fontWeight: FontWeight.w600,
            color: p.text,
          ),
        ),
      ],
    );
  }
}

class _Pill extends StatelessWidget {
  const _Pill({required this.label, required this.fg, required this.bg});

  final String label;
  final Color fg;
  final Color bg;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
      decoration: BoxDecoration(
        color: bg,
        borderRadius: BorderRadius.circular(999),
        border: Border.all(color: fg.withValues(alpha: 0.25)),
      ),
      child: Text(
        label,
        style: TextStyle(
          fontSize: 11,
          fontWeight: FontWeight.w700,
          color: fg,
        ),
      ),
    );
  }
}
