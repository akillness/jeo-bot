import 'package:flutter/material.dart';

import '../models/models.dart';
import '../theme/jeobts_theme.dart';

/// Circular bot avatar displaying bundled character artwork on a peach tint
/// with a deterministic initials fallback and optional status/waiting badge.
class BotAvatar extends StatelessWidget {
  const BotAvatar({
    super.key,
    this.bot,
    this.avatarId,
    this.label = '',
    this.size = 40,
    this.showOnlineDot = false,
    this.waitingCount = 0,
    this.isPaused = false,
    this.borderColor,
  });

  final BotInfo? bot;
  final String? avatarId;
  final String label;
  final double size;
  final bool showOnlineDot;
  final int waitingCount;
  final bool isPaused;
  final Color? borderColor;

  static const Set<String> _knownAvatars = {
    'jeo',
    'nubi',
    'dalkak',
    'kkom',
    'tok',
    'jaekkak',
    'memo',
    'pixel',
  };

  static const List<Color> _fallbackColors = [
    Color(0xFFEA580C),
    Color(0xFF2563EB),
    Color(0xFF0D9488),
    Color(0xFF7C3AED),
    Color(0xFFDB2777),
    Color(0xFF059669),
    Color(0xFFD97706),
    Color(0xFF4F46E5),
  ];

  String get _resolvedAvatarId {
    final raw = (avatarId != null && avatarId!.isNotEmpty)
        ? avatarId!
        : (bot?.avatarId ?? '');
    final lower = raw.toLowerCase();
    return _knownAvatars.contains(lower) ? lower : '';
  }

  String get _resolvedLabel {
    if (label.isNotEmpty) return label;
    if (bot != null) {
      if (bot!.name.isNotEmpty) return bot!.name;
      if (bot!.slug.isNotEmpty) return bot!.slug;
    }
    if (_resolvedAvatarId.isNotEmpty) return _resolvedAvatarId;
    return '?';
  }

  String get _initials {
    final text = _resolvedLabel.trim();
    if (text.isEmpty) return '?';
    final parts = text.split(RegExp(r'\s+')).where((p) => p.isNotEmpty).toList();
    if (parts.length >= 2) {
      return '${parts[0].characters.first}${parts[1].characters.first}'
          .toUpperCase();
    }
    final chars = text.characters;
    return (chars.length >= 2 ? chars.take(2).toString() : chars.first)
        .toUpperCase();
  }

  Color _fallbackColor() {
    final seed = (bot?.slug.isNotEmpty == true ? bot!.slug : _resolvedLabel);
    var hash = 0;
    for (final unit in seed.codeUnits) {
      hash = (hash * 31 + unit) & 0x7FFFFFFF;
    }
    return _fallbackColors[hash % _fallbackColors.length];
  }

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    final resolvedId = _resolvedAvatarId;
    final effectivePaused = isPaused || (bot?.paused ?? false);
    final ringColor = borderColor ?? palette.border.withValues(alpha: 0.7);

    final avatarCore = Container(
      width: size,
      height: size,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        color: palette.jeoPeach,
        border: Border.all(color: ringColor, width: 1),
      ),
      clipBehavior: Clip.antiAlias,
      child: resolvedId.isNotEmpty
          ? Image.asset(
              'assets/avatars/$resolvedId.webp',
              width: size,
              height: size,
              fit: BoxFit.cover,
              errorBuilder: (_, __, ___) => _InitialsFallback(
                initials: _initials,
                background: _fallbackColor(),
                size: size,
              ),
            )
          : _InitialsFallback(
              initials: _initials,
              background: _fallbackColor(),
              size: size,
            ),
    );

    if (waitingCount <= 0 && !showOnlineDot) {
      return avatarCore;
    }

    final dotSize = (size * 0.28).clamp(9.0, 13.0);

    return SizedBox(
      width: size,
      height: size,
      child: Stack(
        clipBehavior: Clip.none,
        children: [
          avatarCore,
          if (waitingCount > 0)
            Positioned(
              right: -2,
              top: -2,
              child: Container(
                constraints: BoxConstraints(
                  minWidth: size * 0.42,
                  minHeight: size * 0.42,
                ),
                padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 1),
                decoration: BoxDecoration(
                  color: palette.confirm,
                  borderRadius: BorderRadius.circular(999),
                  border: Border.all(color: palette.surface, width: 1.5),
                ),
                alignment: Alignment.center,
                child: Text(
                  waitingCount > 9 ? '9+' : '$waitingCount',
                  style: TextStyle(
                    color: palette.confirmInk,
                    fontSize: (size * 0.23).clamp(9.0, 11.0),
                    fontWeight: FontWeight.w700,
                    height: 1.0,
                  ),
                ),
              ),
            )
          else if (showOnlineDot)
            Positioned(
              right: 0,
              bottom: 0,
              child: Container(
                width: dotSize,
                height: dotSize,
                decoration: BoxDecoration(
                  color: effectivePaused ? palette.textMuted : palette.ok,
                  shape: BoxShape.circle,
                  border: Border.all(color: palette.surface, width: 1.8),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _InitialsFallback extends StatelessWidget {
  const _InitialsFallback({
    required this.initials,
    required this.background,
    required this.size,
  });

  final String initials;
  final Color background;
  final double size;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: size,
      height: size,
      color: background.withValues(alpha: 0.16),
      alignment: Alignment.center,
      child: Text(
        initials,
        style: TextStyle(
          color: background,
          fontSize: (size * 0.36).clamp(10.0, 22.0),
          fontWeight: FontWeight.w700,
          letterSpacing: -0.3,
        ),
      ),
    );
  }
}
