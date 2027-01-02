import 'dart:math' as math;

import 'package:flutter/material.dart';

import '../l10n/strings.dart';
import '../models/models.dart';
import 'jeobts_theme.dart';

/// Four-tier responsive viewport classification.
enum ViewportClass {
  compactPhone,
  largePhone,
  tablet,
  desktop,
}

/// User-selectable viewport mode persisted in `SharedPreferences`.
enum ViewportMode {
  auto,
  mobileLinked,
  desktop;

  String get wireName => name;

  static ViewportMode fromWire(String? raw) {
    switch (raw?.trim()) {
      case 'mobileLinked':
      case 'mobile_linked':
      case 'mobile':
        return ViewportMode.mobileLinked;
      case 'desktop':
        return ViewportMode.desktop;
      default:
        return ViewportMode.auto;
    }
  }
}

/// Common mobile logical resolution presets for desktop linked preview.
enum MobileResolutionPreset {
  iphone15Pro(Size(393, 852), 'iPhone 15/16 Pro · 393×852', '393×852'),
  iphoneSe(Size(375, 667), 'iPhone SE · 375×667', '375×667'),
  iphoneProMax(Size(430, 932), 'iPhone Pro Max · 430×932', '430×932'),
  androidCompact(Size(360, 800), 'Android Compact · 360×800', '360×800'),
  androidLarge(Size(412, 915), 'Pixel / Galaxy · 412×915', '412×915'),
  fluidMobile(Size(420, 0), 'Fluid Mobile · 420w', '420w');

  const MobileResolutionPreset(this.size, this.label, this.shortLabel);

  /// Logical viewport dimensions (`height == 0` means fill available height).
  final Size size;
  final String label;
  final String shortLabel;

  bool get isFluidHeight => size.height <= 0;

  String get wireName => name;

  static MobileResolutionPreset fromWire(String? raw) {
    for (final value in MobileResolutionPreset.values) {
      if (value.name == raw?.trim()) return value;
    }
    return MobileResolutionPreset.iphone15Pro;
  }
}

/// Resolved layout metrics for the active screen width and [ViewportMode].
@immutable
class ViewportProfile {
  const ViewportProfile({
    required this.viewportClass,
    required this.width,
    required this.minTouchTarget,
    required this.horizontalPadding,
    required this.showBottomNav,
    required this.useNavigationRail,
    required this.railWidth,
    required this.drawerListWidth,
    required this.sidebarWidth,
    required this.isMobileLayout,
  });

  final ViewportClass viewportClass;
  final double width;
  final double minTouchTarget;
  final double horizontalPadding;
  final bool showBottomNav;
  final bool useNavigationRail;
  final double railWidth;
  final double drawerListWidth;
  final double sidebarWidth;
  final bool isMobileLayout;

  bool get isTablet => viewportClass == ViewportClass.tablet;
  bool get isDesktop => viewportClass == ViewportClass.desktop;

  static ViewportProfile resolve({
    required double width,
    required ViewportMode mode,
  }) {
    if (mode == ViewportMode.mobileLinked) {
      return width < 430
          ? _compactPhone(width)
          : _largePhone(width);
    }
    if (mode == ViewportMode.desktop && width >= 680) {
      return _desktop(width);
    }
    if (width < 430) {
      return _compactPhone(width);
    }
    if (width < 680) {
      return _largePhone(width);
    }
    if (width < 1024) {
      return _tablet(width);
    }
    return _desktop(width);
  }

  static ViewportProfile _compactPhone(double width) {
    return ViewportProfile(
      viewportClass: ViewportClass.compactPhone,
      width: width,
      minTouchTarget: 44,
      horizontalPadding: 12,
      showBottomNav: true,
      useNavigationRail: false,
      railWidth: 0,
      drawerListWidth: 0,
      sidebarWidth: 0,
      isMobileLayout: true,
    );
  }

  static ViewportProfile _largePhone(double width) {
    return ViewportProfile(
      viewportClass: ViewportClass.largePhone,
      width: width,
      minTouchTarget: 44,
      horizontalPadding: 16,
      showBottomNav: true,
      useNavigationRail: false,
      railWidth: 0,
      drawerListWidth: 0,
      sidebarWidth: 0,
      isMobileLayout: true,
    );
  }

  static ViewportProfile _tablet(double width) {
    return ViewportProfile(
      viewportClass: ViewportClass.tablet,
      width: width,
      minTouchTarget: 44,
      horizontalPadding: 16,
      showBottomNav: false,
      useNavigationRail: true,
      railWidth: 72,
      drawerListWidth: 280,
      sidebarWidth: 0,
      isMobileLayout: false,
    );
  }

  static ViewportProfile _desktop(double width) {
    return ViewportProfile(
      viewportClass: ViewportClass.desktop,
      width: width,
      minTouchTarget: 36,
      horizontalPadding: 16,
      showBottomNav: false,
      useNavigationRail: false,
      railWidth: 0,
      drawerListWidth: 0,
      sidebarWidth: (width * 0.25).clamp(260.0, 300.0).toDouble(),
      isMobileLayout: false,
    );
  }
}

/// Optional desktop preview shell that renders the app at an authentic mobile
/// logical resolution while clamping OS text scaling across all form factors.
class MobileViewportFrame extends StatelessWidget {
  const MobileViewportFrame({
    super.key,
    required this.mode,
    required this.preset,
    required this.hostOs,
    required this.strings,
    required this.onPresetChanged,
    required this.onExitMobileMode,
    required this.child,
  });

  final ViewportMode mode;
  final MobileResolutionPreset preset;
  final HostOsKind hostOs;
  final AppStrings strings;
  final ValueChanged<MobileResolutionPreset> onPresetChanged;
  final VoidCallback onExitMobileMode;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final outerMq = MediaQuery.of(context);
    final clampedScaler = outerMq.textScaler.clamp(
      minScaleFactor: 0.9,
      maxScaleFactor: 1.2,
    );

    return LayoutBuilder(
      builder: (context, constraints) {
        final availW = constraints.maxWidth.isFinite
            ? constraints.maxWidth
            : outerMq.size.width;
        final availH = constraints.maxHeight.isFinite
            ? constraints.maxHeight
            : outerMq.size.height;

        final showFrame =
            mode == ViewportMode.mobileLinked && availW >= 600;
        if (!showFrame) {
          return MediaQuery(
            data: outerMq.copyWith(textScaler: clampedScaler),
            child: child,
          );
        }

        final palette = context.palette;
        final frameW = math.max(
          280.0,
          math.min(preset.size.width, availW - 32.0),
        );
        final maxFrameH = math.max(240.0, availH - 72.0);
        final frameH = preset.isFluidHeight
            ? maxFrameH
            : math.min(preset.size.height, maxFrameH);

        return Material(
          color: palette.bg,
          child: MediaQuery(
            data: outerMq.copyWith(textScaler: clampedScaler),
            child: Column(
              children: [
                _LinkedViewportTopBar(
                  preset: preset,
                  hostOs: hostOs,
                  strings: strings,
                  onPresetChanged: onPresetChanged,
                  onExitMobileMode: onExitMobileMode,
                ),
                Expanded(
                  child: Center(
                    child: Container(
                      key: const Key('mobile_viewport_frame_box'),
                      width: frameW,
                      height: frameH,
                      decoration: BoxDecoration(
                        color: palette.surface,
                        borderRadius: BorderRadius.circular(28),
                        border: Border.all(
                          color: palette.borderStrong,
                          width: 2,
                        ),
                        boxShadow: [
                          BoxShadow(
                            color: Colors.black.withValues(alpha: 0.14),
                            blurRadius: 28,
                            offset: const Offset(0, 10),
                          ),
                        ],
                      ),
                      clipBehavior: Clip.antiAlias,
                      child: ClipRRect(
                        borderRadius: BorderRadius.circular(26),
                        child: MediaQuery(
                          data: outerMq.copyWith(
                            size: Size(frameW, frameH),
                            textScaler: clampedScaler,
                            padding: EdgeInsets.zero,
                            viewPadding: EdgeInsets.zero,
                          ),
                          child: child,
                        ),
                      ),
                    ),
                  ),
                ),
              ],
            ),
          ),
        );
      },
    );
  }
}

class _LinkedViewportTopBar extends StatelessWidget {
  const _LinkedViewportTopBar({
    required this.preset,
    required this.hostOs,
    required this.strings,
    required this.onPresetChanged,
    required this.onExitMobileMode,
  });

  final MobileResolutionPreset preset;
  final HostOsKind hostOs;
  final AppStrings strings;
  final ValueChanged<MobileResolutionPreset> onPresetChanged;
  final VoidCallback onExitMobileMode;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    return Container(
      height: 50,
      width: double.infinity,
      padding: const EdgeInsets.symmetric(horizontal: 12),
      decoration: BoxDecoration(
        color: palette.surface,
        border: Border(bottom: BorderSide(color: palette.border)),
      ),
      child: Row(
        children: [
          Icon(Icons.smartphone_rounded, size: 17, color: palette.accent),
          const SizedBox(width: 7),
          Flexible(
            child: Text(
              '${strings.mobileLinkedLabel} · ${preset.shortLabel}',
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontSize: 12.5,
                fontWeight: FontWeight.w700,
                color: palette.text,
              ),
            ),
          ),
          const SizedBox(width: 10),
          DropdownButtonHideUnderline(
            child: DropdownButton<MobileResolutionPreset>(
              key: const Key('dropdown_mobile_preset'),
              value: preset,
              isDense: true,
              borderRadius: BorderRadius.circular(10),
              style: TextStyle(
                fontSize: 12,
                fontWeight: FontWeight.w600,
                color: palette.textSecondary,
              ),
              dropdownColor: palette.surface,
              items: [
                for (final item in MobileResolutionPreset.values)
                  DropdownMenuItem<MobileResolutionPreset>(
                    value: item,
                    child: Text(item.label),
                  ),
              ],
              onChanged: (value) {
                if (value != null) onPresetChanged(value);
              },
            ),
          ),
          const SizedBox(width: 8),
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
            decoration: BoxDecoration(
              color: palette.surface2,
              borderRadius: BorderRadius.circular(999),
              border: Border.all(color: palette.border),
            ),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(
                  switch (hostOs) {
                    HostOsKind.macos => Icons.laptop_mac_rounded,
                    HostOsKind.windows => Icons.desktop_windows_rounded,
                    HostOsKind.linux => Icons.terminal_rounded,
                    HostOsKind.other => Icons.computer_rounded,
                  },
                  size: 13,
                  color: palette.textSecondary,
                ),
                const SizedBox(width: 4),
                Text(
                  hostOs.displayLabel,
                  style: TextStyle(
                    fontSize: 11,
                    fontWeight: FontWeight.w600,
                    color: palette.textSecondary,
                  ),
                ),
              ],
            ),
          ),
          const Spacer(),
          FilledButton.tonalIcon(
            key: const Key('btn_exit_mobile_viewport'),
            onPressed: onExitMobileMode,
            style: FilledButton.styleFrom(
              visualDensity: VisualDensity.compact,
              minimumSize: const Size(0, 32),
              padding: const EdgeInsets.symmetric(horizontal: 10),
            ),
            icon: const Icon(Icons.open_in_full_rounded, size: 15),
            label: Text(
              strings.fullDesktopBtn,
              style: const TextStyle(
                fontSize: 12,
                fontWeight: FontWeight.w700,
              ),
            ),
          ),
        ],
      ),
    );
  }
}
