import 'package:flutter/material.dart';

/// Semantic color tokens mirroring `crates/jeo-bot-orch/assets/css/010-base.css`.
@immutable
class JeoPalette extends ThemeExtension<JeoPalette> {
  const JeoPalette({
    required this.bg,
    required this.sidebar,
    required this.sidebarHover,
    required this.surface,
    required this.surface2,
    required this.border,
    required this.borderStrong,
    required this.text,
    required this.textSecondary,
    required this.textMuted,
    required this.accent,
    required this.accentSoft,
    required this.confirm,
    required this.confirmInk,
    required this.confirmSoft,
    required this.confirmBorder,
    required this.warn,
    required this.warnSoft,
    required this.ok,
    required this.okSoft,
    required this.err,
    required this.errSoft,
    required this.jeoPeach,
    required this.discordFg,
    required this.discordSoft,
    required this.slackFg,
    required this.slackSoft,
  });

  final Color bg;
  final Color sidebar;
  final Color sidebarHover;
  final Color surface;
  final Color surface2;
  final Color border;
  final Color borderStrong;
  final Color text;
  final Color textSecondary;
  final Color textMuted;
  final Color accent;
  final Color accentSoft;
  final Color confirm;
  final Color confirmInk;
  final Color confirmSoft;
  final Color confirmBorder;
  final Color warn;
  final Color warnSoft;
  final Color ok;
  final Color okSoft;
  final Color err;
  final Color errSoft;
  final Color jeoPeach;
  final Color discordFg;
  final Color discordSoft;
  final Color slackFg;
  final Color slackSoft;

  static const JeoPalette light = JeoPalette(
    bg: Color(0xFFF5F5F5),
    sidebar: Color(0xFFF5F5F5),
    sidebarHover: Color(0xFFEAEAEA),
    surface: Color(0xFFFFFFFF),
    surface2: Color(0xFFFAFAFA),
    border: Color(0xFFE5E5E5),
    borderStrong: Color(0xFFD4D4D8),
    text: Color(0xFF0A0A0A),
    textSecondary: Color(0xFF3F3F46),
    textMuted: Color(0xFF696969),
    accent: Color(0xFF2563EB),
    accentSoft: Color(0x142563EB),
    confirm: Color(0xFFC2410C),
    confirmInk: Color(0xFFFFFFFF),
    confirmSoft: Color(0xFFFFF7ED),
    confirmBorder: Color(0x59EA580C),
    warn: Color(0xFFA16207),
    warnSoft: Color(0xFFFEFCE8),
    ok: Color(0xFF15803D),
    okSoft: Color(0xFFF0FDF4),
    err: Color(0xFFC81E1E),
    errSoft: Color(0xFFFEF2F2),
    jeoPeach: Color(0xFFFFE0D6),
    discordFg: Color(0xFF4752C4),
    discordSoft: Color(0x1C5865F2),
    slackFg: Color(0xFF611F69),
    slackSoft: Color(0x17611F69),
  );

  static const JeoPalette dark = JeoPalette(
    bg: Color(0xFF0D0D0D),
    sidebar: Color(0xFF121212),
    sidebarHover: Color(0xFF1E1E1E),
    surface: Color(0xFF171717),
    surface2: Color(0xFF1F1F1F),
    border: Color(0xFF2A2A2A),
    borderStrong: Color(0xFF3A3A3A),
    text: Color(0xFFF0F0F0),
    textSecondary: Color(0xFFC4C4C8),
    textMuted: Color(0xFF9A9AA2),
    accent: Color(0xFF60A5FA),
    accentSoft: Color(0x243B82F6),
    confirm: Color(0xFFFB923C),
    confirmInk: Color(0xFF1A0F02),
    confirmSoft: Color(0x21F97316),
    confirmBorder: Color(0x61FB923C),
    warn: Color(0xFFFBBF24),
    warnSoft: Color(0x21FBBF24),
    ok: Color(0xFF4ADE80),
    okSoft: Color(0x1F4ADE80),
    err: Color(0xFFF87171),
    errSoft: Color(0x21F87171),
    jeoPeach: Color(0xFF3B241E),
    discordFg: Color(0xFFA5B4FC),
    discordSoft: Color(0x335865F2),
    slackFg: Color(0xFFE2A4E8),
    slackSoft: Color(0x24D675E0),
  );

  @override
  JeoPalette copyWith({
    Color? bg,
    Color? sidebar,
    Color? sidebarHover,
    Color? surface,
    Color? surface2,
    Color? border,
    Color? borderStrong,
    Color? text,
    Color? textSecondary,
    Color? textMuted,
    Color? accent,
    Color? accentSoft,
    Color? confirm,
    Color? confirmInk,
    Color? confirmSoft,
    Color? confirmBorder,
    Color? warn,
    Color? warnSoft,
    Color? ok,
    Color? okSoft,
    Color? err,
    Color? errSoft,
    Color? jeoPeach,
    Color? discordFg,
    Color? discordSoft,
    Color? slackFg,
    Color? slackSoft,
  }) {
    return JeoPalette(
      bg: bg ?? this.bg,
      sidebar: sidebar ?? this.sidebar,
      sidebarHover: sidebarHover ?? this.sidebarHover,
      surface: surface ?? this.surface,
      surface2: surface2 ?? this.surface2,
      border: border ?? this.border,
      borderStrong: borderStrong ?? this.borderStrong,
      text: text ?? this.text,
      textSecondary: textSecondary ?? this.textSecondary,
      textMuted: textMuted ?? this.textMuted,
      accent: accent ?? this.accent,
      accentSoft: accentSoft ?? this.accentSoft,
      confirm: confirm ?? this.confirm,
      confirmInk: confirmInk ?? this.confirmInk,
      confirmSoft: confirmSoft ?? this.confirmSoft,
      confirmBorder: confirmBorder ?? this.confirmBorder,
      warn: warn ?? this.warn,
      warnSoft: warnSoft ?? this.warnSoft,
      ok: ok ?? this.ok,
      okSoft: okSoft ?? this.okSoft,
      err: err ?? this.err,
      errSoft: errSoft ?? this.errSoft,
      jeoPeach: jeoPeach ?? this.jeoPeach,
      discordFg: discordFg ?? this.discordFg,
      discordSoft: discordSoft ?? this.discordSoft,
      slackFg: slackFg ?? this.slackFg,
      slackSoft: slackSoft ?? this.slackSoft,
    );
  }

  @override
  JeoPalette lerp(ThemeExtension<JeoPalette>? other, double t) {
    if (other is! JeoPalette) return this;
    return JeoPalette(
      bg: Color.lerp(bg, other.bg, t)!,
      sidebar: Color.lerp(sidebar, other.sidebar, t)!,
      sidebarHover: Color.lerp(sidebarHover, other.sidebarHover, t)!,
      surface: Color.lerp(surface, other.surface, t)!,
      surface2: Color.lerp(surface2, other.surface2, t)!,
      border: Color.lerp(border, other.border, t)!,
      borderStrong: Color.lerp(borderStrong, other.borderStrong, t)!,
      text: Color.lerp(text, other.text, t)!,
      textSecondary: Color.lerp(textSecondary, other.textSecondary, t)!,
      textMuted: Color.lerp(textMuted, other.textMuted, t)!,
      accent: Color.lerp(accent, other.accent, t)!,
      accentSoft: Color.lerp(accentSoft, other.accentSoft, t)!,
      confirm: Color.lerp(confirm, other.confirm, t)!,
      confirmInk: Color.lerp(confirmInk, other.confirmInk, t)!,
      confirmSoft: Color.lerp(confirmSoft, other.confirmSoft, t)!,
      confirmBorder: Color.lerp(confirmBorder, other.confirmBorder, t)!,
      warn: Color.lerp(warn, other.warn, t)!,
      warnSoft: Color.lerp(warnSoft, other.warnSoft, t)!,
      ok: Color.lerp(ok, other.ok, t)!,
      okSoft: Color.lerp(okSoft, other.okSoft, t)!,
      err: Color.lerp(err, other.err, t)!,
      errSoft: Color.lerp(errSoft, other.errSoft, t)!,
      jeoPeach: Color.lerp(jeoPeach, other.jeoPeach, t)!,
      discordFg: Color.lerp(discordFg, other.discordFg, t)!,
      discordSoft: Color.lerp(discordSoft, other.discordSoft, t)!,
      slackFg: Color.lerp(slackFg, other.slackFg, t)!,
      slackSoft: Color.lerp(slackSoft, other.slackSoft, t)!,
    );
  }
}

extension JeoPaletteContext on BuildContext {
  JeoPalette get palette =>
      Theme.of(this).extension<JeoPalette>() ?? JeoPalette.light;
}

class JeoBtsTheme {
  const JeoBtsTheme._();

  static ThemeData light({bool compact = false}) =>
      _build(Brightness.light, JeoPalette.light, compact: compact);

  static ThemeData dark({bool compact = false}) =>
      _build(Brightness.dark, JeoPalette.dark, compact: compact);

  static ThemeData _build(
    Brightness brightness,
    JeoPalette p, {
    required bool compact,
  }) {
    final radius = compact ? 8.0 : 12.0;
    final colorScheme = ColorScheme(
      brightness: brightness,
      primary: p.accent,
      onPrimary: Colors.white,
      secondary: p.confirm,
      onSecondary: p.confirmInk,
      error: p.err,
      onError: Colors.white,
      surface: p.surface,
      onSurface: p.text,
      outline: p.border,
      outlineVariant: p.borderStrong,
    );

    return ThemeData(
      useMaterial3: true,
      brightness: brightness,
      colorScheme: colorScheme,
      scaffoldBackgroundColor: p.bg,
      canvasColor: p.bg,
      dividerColor: p.border,
      visualDensity: compact ? VisualDensity.compact : VisualDensity.standard,
      extensions: [p],
      appBarTheme: AppBarTheme(
        backgroundColor: p.surface,
        foregroundColor: p.text,
        elevation: 0,
        scrolledUnderElevation: 0,
        centerTitle: false,
        titleTextStyle: TextStyle(
          color: p.text,
          fontSize: compact ? 15 : 16,
          fontWeight: FontWeight.w700,
          letterSpacing: -0.2,
        ),
      ),
      cardTheme: CardTheme(
        color: p.surface,
        elevation: 0,
        margin: EdgeInsets.zero,
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(radius),
          side: BorderSide(color: p.border),
        ),
      ),
      inputDecorationTheme: InputDecorationTheme(
        filled: true,
        fillColor: p.surface2,
        isDense: compact,
        contentPadding: EdgeInsets.symmetric(
          horizontal: compact ? 12 : 14,
          vertical: compact ? 10 : 12,
        ),
        border: OutlineInputBorder(
          borderRadius: BorderRadius.circular(radius),
          borderSide: BorderSide(color: p.border),
        ),
        enabledBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(radius),
          borderSide: BorderSide(color: p.border),
        ),
        focusedBorder: OutlineInputBorder(
          borderRadius: BorderRadius.circular(radius),
          borderSide: BorderSide(color: p.accent, width: 1.5),
        ),
        hintStyle: TextStyle(color: p.textMuted),
      ),
      navigationBarTheme: NavigationBarThemeData(
        backgroundColor: p.surface,
        indicatorColor: p.accentSoft,
        elevation: 0,
        height: compact ? 60 : 68,
        labelTextStyle: WidgetStateProperty.resolveWith((states) {
          final selected = states.contains(WidgetState.selected);
          return TextStyle(
            fontSize: 11.5,
            fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
            color: selected ? p.accent : p.textMuted,
          );
        }),
        iconTheme: WidgetStateProperty.resolveWith((states) {
          final selected = states.contains(WidgetState.selected);
          return IconThemeData(
            color: selected ? p.accent : p.textMuted,
            size: 22,
          );
        }),
      ),
      dividerTheme: DividerThemeData(color: p.border, thickness: 1, space: 1),
      chipTheme: ChipThemeData(
        backgroundColor: p.surface2,
        selectedColor: p.accentSoft,
        side: BorderSide(color: p.border),
        shape: RoundedRectangleBorder(
          borderRadius: BorderRadius.circular(999),
        ),
        labelStyle: TextStyle(fontSize: 12.5, color: p.textSecondary),
      ),
      snackBarTheme: SnackBarThemeData(
        behavior: SnackBarBehavior.floating,
        backgroundColor: brightness == Brightness.light
            ? const Color(0xFF1F2937)
            : const Color(0xFFF4F4F5),
        contentTextStyle: TextStyle(
          color: brightness == Brightness.light
              ? Colors.white
              : const Color(0xFF171717),
        ),
        shape: RoundedRectangleBorder(borderRadius: BorderRadius.circular(10)),
      ),
      filledButtonTheme: FilledButtonThemeData(
        style: FilledButton.styleFrom(
          minimumSize: Size(0, compact ? 38 : 44),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(radius),
          ),
        ),
      ),
      outlinedButtonTheme: OutlinedButtonThemeData(
        style: OutlinedButton.styleFrom(
          minimumSize: Size(0, compact ? 38 : 44),
          side: BorderSide(color: p.borderStrong),
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(radius),
          ),
        ),
      ),
    );
  }
}
