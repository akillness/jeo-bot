import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../l10n/strings.dart';
import '../state/app_controller.dart';
import '../theme/jeobts_theme.dart';
import '../theme/viewport_profile.dart';
import '../widgets/chat_list.dart';
import 'activity_screen.dart';
import 'chat_screen.dart';
import 'connect_screen.dart';
import 'settings_screen.dart';
import 'team_monitor_screen.dart';

/// Adaptive application shell with 4-tier [ViewportProfile] breakpoints:
/// - Compact / Large Phone (`< 680dp`, or `MobileViewportFrame`): bottom
///   [NavigationBar] and pushed [ChatScreen].
/// - Tablet (`680–1023dp`): 72px [NavigationRail] + 280px [ChatList] drawer +
///   main workspace pane.
/// - Desktop (`>= 1024dp`): responsive 260–300px sidebar with brand, Mobile View
///   toggle, [ChatList], bottom nav items, and main workspace pane.
class HomeShell extends StatefulWidget {
  const HomeShell({
    super.key,
    required this.controller,
  });

  final AppController controller;

  @override
  State<HomeShell> createState() => _HomeShellState();
}

class _HomeShellState extends State<HomeShell> {
  final FocusNode _searchFocusNode = FocusNode();
  bool _mobileChatOpen = false;

  @override
  void dispose() {
    _searchFocusNode.dispose();
    super.dispose();
  }

  void _focusSearch(bool isDesktop) {
    final c = widget.controller;
    if (isDesktop) {
      c.setDesktopNavIndex(0);
    } else {
      c.setMobileNavIndex(0);
      if (_mobileChatOpen) {
        setState(() => _mobileChatOpen = false);
      }
    }
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (_searchFocusNode.canRequestFocus) {
        _searchFocusNode.requestFocus();
      }
    });
  }

  void _startNewChat(bool isDesktop) {
    final c = widget.controller;
    c.startNewConversation();
    if (isDesktop) {
      c.setDesktopNavIndex(0);
    } else if (c.activeTarget != null) {
      c.setMobileNavIndex(0);
      setState(() => _mobileChatOpen = true);
    }
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.controller,
      builder: (context, _) {
        final c = widget.controller;
        final palette = context.palette;
        final strings = c.strings;

        return MobileViewportFrame(
          mode: c.viewportMode,
          preset: c.mobilePreset,
          hostOs: AppController.localHostOs(),
          strings: strings,
          onPresetChanged: c.setMobilePreset,
          onExitMobileMode: () => c.setViewportMode(ViewportMode.desktop),
          child: LayoutBuilder(
            builder: (context, constraints) {
              final profile = ViewportProfile.resolve(
                width: constraints.maxWidth,
                mode: c.viewportMode,
              );
              final isMobile = profile.isMobileLayout;
              final usesWideNav = !isMobile;

              return CallbackShortcuts(
                bindings: <ShortcutActivator, VoidCallback>{
                  const SingleActivator(LogicalKeyboardKey.keyK, meta: true):
                      () => _focusSearch(usesWideNav),
                  const SingleActivator(LogicalKeyboardKey.keyK, control: true):
                      () => _focusSearch(usesWideNav),
                  const SingleActivator(LogicalKeyboardKey.keyN, meta: true):
                      () => _startNewChat(usesWideNav),
                  const SingleActivator(LogicalKeyboardKey.keyN, control: true):
                      () => _startNewChat(usesWideNav),
                },
                child: Focus(
                  autofocus: true,
                  child: PopScope(
                    canPop: usesWideNav || !_mobileChatOpen,
                    onPopInvokedWithResult: (didPop, _) {
                      if (!didPop && isMobile && _mobileChatOpen) {
                        setState(() => _mobileChatOpen = false);
                      }
                    },
                    child: Scaffold(
                      backgroundColor: palette.bg,
                      bottomNavigationBar: (profile.showBottomNav &&
                              !(c.mobileNavIndex == 0 &&
                                  _mobileChatOpen &&
                                  c.activeTarget != null))
                          ? _MobileNavBar(
                              controller: c,
                              onSelect: (index) {
                                c.setMobileNavIndex(index);
                                if (index != 0 && _mobileChatOpen) {
                                  setState(() => _mobileChatOpen = false);
                                }
                              },
                            )
                          : null,
                      body: Stack(
                        children: [
                          Column(
                            children: [
                              _StatusBanner(
                                controller: c,
                                strings: strings,
                              ),
                              Expanded(
                                child: profile.isDesktop
                                    ? _buildDesktopLayout(
                                        c,
                                        strings,
                                        palette,
                                        profile.sidebarWidth,
                                      )
                                    : (profile.useNavigationRail
                                        ? _buildTabletLayout(
                                            c,
                                            strings,
                                            palette,
                                            profile,
                                          )
                                        : _buildMobileLayout(
                                            c,
                                            strings,
                                            palette,
                                          )),
                              ),
                            ],
                          ),
                          // Floating toast overlay
                          if (c.toasts.isNotEmpty)
                            _ToastOverlay(
                              controller: c,
                              isDesktop: usesWideNav,
                            ),
                        ],
                      ),
                    ),
                  ),
                ),
              );
            },
          ),
        );
      },
    );
  }

  Widget _buildDesktopLayout(
    AppController c,
    AppStrings strings,
    JeoPalette palette,
    double sidebarWidth,
  ) {
    final compact = c.compactDensity;
    final waiting = c.waitingCount;

    final Widget mainPane = switch (c.desktopNavIndex) {
      1 => ActivityScreen(controller: c),
      2 => TeamMonitorScreen(controller: c),
      3 => SettingsScreen(controller: c),
      _ => ChatScreen(controller: c),
    };

    return Row(
      children: [
        // Responsive 260-300px left sidebar
        Container(
          width: sidebarWidth,
          decoration: BoxDecoration(
            color: palette.sidebar,
            border: Border(right: BorderSide(color: palette.border)),
          ),
          child: SafeArea(
            right: false,
            child: Column(
              children: [
                // Brand header
                Padding(
                  padding: EdgeInsets.fromLTRB(
                    12,
                    compact ? 10 : 12,
                    8,
                    compact ? 8 : 10,
                  ),
                  child: Row(
                    children: [
                      ClipRRect(
                        borderRadius: BorderRadius.circular(8),
                        child: Image.asset(
                          'assets/icons/icon-512.png',
                          width: 28,
                          height: 28,
                          fit: BoxFit.cover,
                          errorBuilder: (_, __, ___) => Container(
                            width: 28,
                            height: 28,
                            color: palette.accentSoft,
                            alignment: Alignment.center,
                            child: Icon(
                              Icons.bolt_rounded,
                              size: 16,
                              color: palette.accent,
                            ),
                          ),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          strings.appName,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: TextStyle(
                            fontSize: 16,
                            fontWeight: FontWeight.w800,
                            color: palette.text,
                            letterSpacing: -0.3,
                          ),
                        ),
                      ),
                      IconButton(
                        key: const Key('btn_toggle_mobile_viewport'),
                        tooltip: strings.mobileViewTooltip,
                        visualDensity: VisualDensity.compact,
                        constraints: const BoxConstraints(
                          minWidth: 30,
                          minHeight: 30,
                        ),
                        padding: EdgeInsets.zero,
                        onPressed: () =>
                            c.setViewportMode(ViewportMode.mobileLinked),
                        icon: Icon(
                          Icons.smartphone_rounded,
                          size: 17,
                          color: palette.textSecondary,
                        ),
                      ),
                      const SizedBox(width: 4),
                      _ConnectionModeBadge(
                        controller: c,
                        onTap: () => ConnectScreen.show(context, c),
                      ),
                    ],
                  ),
                ),
                Divider(color: palette.border, height: 1),

                // Chat list
                Expanded(
                  child: ChatList(
                    controller: c,
                    searchFocusNode: _searchFocusNode,
                    onTargetSelected: (_) {
                      if (c.desktopNavIndex != 0) {
                        c.setDesktopNavIndex(0);
                      }
                    },
                  ),
                ),

                // Bottom navigation rail items
                Container(
                  padding: const EdgeInsets.fromLTRB(8, 6, 8, 8),
                  decoration: BoxDecoration(
                    color: palette.sidebar,
                    border: Border(top: BorderSide(color: palette.border)),
                  ),
                  child: Column(
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      _SidebarNavItem(
                        icon: Icons.notifications_none_rounded,
                        selectedIcon: Icons.notifications_rounded,
                        label: strings.navActivity,
                        selected: c.desktopNavIndex == 1,
                        badgeCount: waiting,
                        onTap: () => c.setDesktopNavIndex(1),
                      ),
                      _SidebarNavItem(
                        icon: Icons.hub_outlined,
                        selectedIcon: Icons.hub_rounded,
                        label: strings.navTeam,
                        selected: c.desktopNavIndex == 2,
                        onTap: () => c.setDesktopNavIndex(2),
                      ),
                      _SidebarNavItem(
                        icon: Icons.settings_outlined,
                        selectedIcon: Icons.settings_rounded,
                        label: strings.navSettings,
                        selected: c.desktopNavIndex == 3,
                        onTap: () => c.setDesktopNavIndex(3),
                      ),
                    ],
                  ),
                ),
              ],
            ),
          ),
        ),

        // Main pane
        Expanded(child: mainPane),
      ],
    );
  }

  Widget _buildTabletLayout(
    AppController c,
    AppStrings strings,
    JeoPalette palette,
    ViewportProfile profile,
  ) {
    final waiting = c.waitingCount;
    final Widget mainPane = switch (c.desktopNavIndex) {
      1 => ActivityScreen(controller: c),
      2 => TeamMonitorScreen(controller: c),
      3 => SettingsScreen(controller: c),
      _ => ChatScreen(controller: c),
    };

    return Row(
      children: [
        SafeArea(
          right: false,
          child: SizedBox(
            width: profile.railWidth,
            child: NavigationRail(
              backgroundColor: palette.sidebar,
              selectedIndex: c.desktopNavIndex.clamp(0, 3),
              labelType: NavigationRailLabelType.all,
              onDestinationSelected: c.setDesktopNavIndex,
              leading: Padding(
                padding: const EdgeInsets.only(top: 6, bottom: 8),
                child: ClipRRect(
                  borderRadius: BorderRadius.circular(8),
                  child: Image.asset(
                    'assets/icons/icon-512.png',
                    width: 28,
                    height: 28,
                    fit: BoxFit.cover,
                    errorBuilder: (_, __, ___) => Icon(
                      Icons.bolt_rounded,
                      size: 20,
                      color: palette.accent,
                    ),
                  ),
                ),
              ),
              trailing: Padding(
                padding: const EdgeInsets.only(top: 8),
                child: IconButton(
                  key: const Key('btn_toggle_mobile_viewport'),
                  tooltip: strings.mobileViewTooltip,
                  onPressed: () =>
                      c.setViewportMode(ViewportMode.mobileLinked),
                  icon: Icon(
                    Icons.smartphone_rounded,
                    size: 19,
                    color: palette.textSecondary,
                  ),
                ),
              ),
              destinations: [
                NavigationRailDestination(
                  icon: const Icon(Icons.chat_bubble_outline_rounded),
                  selectedIcon: const Icon(Icons.chat_bubble_rounded),
                  label: Text(strings.navChats),
                ),
                NavigationRailDestination(
                  icon: Badge(
                    isLabelVisible: waiting > 0,
                    backgroundColor: palette.confirm,
                    textColor: palette.confirmInk,
                    label: Text(waiting > 99 ? '99+' : '$waiting'),
                    child: const Icon(Icons.notifications_none_rounded),
                  ),
                  selectedIcon: Badge(
                    isLabelVisible: waiting > 0,
                    backgroundColor: palette.confirm,
                    textColor: palette.confirmInk,
                    label: Text(waiting > 99 ? '99+' : '$waiting'),
                    child: const Icon(Icons.notifications_rounded),
                  ),
                  label: Text(strings.navActivity),
                ),
                NavigationRailDestination(
                  icon: const Icon(Icons.hub_outlined),
                  selectedIcon: const Icon(Icons.hub_rounded),
                  label: Text(strings.navTeam),
                ),
                NavigationRailDestination(
                  icon: const Icon(Icons.settings_outlined),
                  selectedIcon: const Icon(Icons.settings_rounded),
                  label: Text(strings.navSettings),
                ),
              ],
            ),
          ),
        ),
        VerticalDivider(width: 1, color: palette.border),
        if (c.desktopNavIndex == 0) ...[
          Container(
            width: profile.drawerListWidth,
            decoration: BoxDecoration(
              color: palette.sidebar,
              border: Border(right: BorderSide(color: palette.border)),
            ),
            child: SafeArea(
              left: false,
              right: false,
              child: ChatList(
                controller: c,
                searchFocusNode: _searchFocusNode,
                onTargetSelected: (_) {
                  if (c.desktopNavIndex != 0) {
                    c.setDesktopNavIndex(0);
                  }
                },
              ),
            ),
          ),
        ],
        Expanded(child: mainPane),
      ],
    );
  }

  Widget _buildMobileLayout(
    AppController c,
    AppStrings strings,
    JeoPalette palette,
  ) {
    if (c.mobileNavIndex == 0 && _mobileChatOpen && c.activeTarget != null) {
      return SafeArea(
        bottom: false,
        child: ChatScreen(
          controller: c,
          showBackButton: true,
          onBack: () => setState(() => _mobileChatOpen = false),
        ),
      );
    }

    if (c.mobileNavIndex == 1) {
      return ActivityScreen(controller: c);
    }
    if (c.mobileNavIndex == 2) {
      return TeamMonitorScreen(controller: c);
    }
    if (c.mobileNavIndex == 3) {
      return SettingsScreen(controller: c);
    }

    // Mobile Chats list tab
    return SafeArea(
      bottom: false,
      child: Column(
        children: [
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
            decoration: BoxDecoration(
              color: palette.surface,
              border: Border(bottom: BorderSide(color: palette.border)),
            ),
            child: Row(
              children: [
                ClipRRect(
                  borderRadius: BorderRadius.circular(8),
                  child: Image.asset(
                    'assets/icons/icon-512.png',
                    width: 28,
                    height: 28,
                    fit: BoxFit.cover,
                    errorBuilder: (_, __, ___) => Icon(
                      Icons.bolt_rounded,
                      size: 20,
                      color: palette.accent,
                    ),
                  ),
                ),
                const SizedBox(width: 9),
                Text(
                  strings.appName,
                  style: TextStyle(
                    fontSize: 17,
                    fontWeight: FontWeight.w800,
                    color: palette.text,
                    letterSpacing: -0.3,
                  ),
                ),
                const Spacer(),
                _ConnectionModeBadge(
                  controller: c,
                  onTap: () => ConnectScreen.show(context, c),
                ),
              ],
            ),
          ),
          Expanded(
            child: ChatList(
              controller: c,
              searchFocusNode: _searchFocusNode,
              onTargetSelected: (_) => setState(() => _mobileChatOpen = true),
            ),
          ),
        ],
      ),
    );
  }
}

class _StatusBanner extends StatelessWidget {
  const _StatusBanner({
    required this.controller,
    required this.strings,
  });

  final AppController controller;
  final AppStrings strings;

  @override
  Widget build(BuildContext context) {
    final conn = controller.connection;
    final palette = context.palette;

    if (!conn.isDemo && conn.connected) {
      return const SizedBox.shrink();
    }

    final isDemo = conn.isDemo;
    final bg = isDemo ? palette.accentSoft : palette.errSoft;
    final fg = isDemo ? palette.accent : palette.err;
    final border = isDemo
        ? palette.accent.withValues(alpha: 0.25)
        : palette.err.withValues(alpha: 0.3);

    return Container(
      width: double.infinity,
      decoration: BoxDecoration(
        color: bg,
        border: Border(bottom: BorderSide(color: border)),
      ),
      child: SafeArea(
        bottom: false,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
          child: Row(
            children: [
              Icon(
                isDemo ? Icons.explore_outlined : Icons.cloud_off_rounded,
                size: 16,
                color: fg,
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  isDemo ? strings.demoBanner : strings.disconnectedBanner,
                  maxLines: 2,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontSize: 12,
                    fontWeight: FontWeight.w600,
                    color: fg,
                  ),
                ),
              ),
              const SizedBox(width: 8),
              TextButton(
                onPressed: isDemo
                    ? () => ConnectScreen.show(context, controller)
                    : () => controller.refreshAll(),
                style: TextButton.styleFrom(
                  foregroundColor: fg,
                  backgroundColor: palette.surface.withValues(alpha: 0.72),
                  padding: const EdgeInsets.symmetric(
                    horizontal: 10,
                    vertical: 4,
                  ),
                  minimumSize: const Size(0, 28),
                  shape: RoundedRectangleBorder(
                    borderRadius: BorderRadius.circular(8),
                    side: BorderSide(color: border),
                  ),
                ),
                child: Text(
                  isDemo ? strings.connectServer : strings.retry,
                  style: const TextStyle(
                    fontSize: 11.5,
                    fontWeight: FontWeight.w700,
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _ConnectionModeBadge extends StatelessWidget {
  const _ConnectionModeBadge({
    required this.controller,
    required this.onTap,
  });

  final AppController controller;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    final strings = controller.strings;
    final conn = controller.connection;

    final String label;
    final Color fg;
    final Color bg;
    if (conn.isDemo) {
      label = strings.modeDemo;
      fg = palette.accent;
      bg = palette.accentSoft;
    } else if (!conn.connected) {
      label = '!';
      fg = palette.err;
      bg = palette.errSoft;
    } else if (conn.isPaired) {
      label = strings.modePaired;
      fg = palette.ok;
      bg = palette.okSoft;
    } else {
      label = strings.modeLocal;
      fg = palette.ok;
      bg = palette.okSoft;
    }

    return Material(
      color: bg,
      borderRadius: BorderRadius.circular(999),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(999),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3.5),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(999),
            border: Border.all(color: fg.withValues(alpha: 0.3)),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                width: 6,
                height: 6,
                decoration: BoxDecoration(color: fg, shape: BoxShape.circle),
              ),
              const SizedBox(width: 4),
              Text(
                label,
                style: TextStyle(
                  fontSize: 11,
                  fontWeight: FontWeight.w700,
                  color: fg,
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _SidebarNavItem extends StatelessWidget {
  const _SidebarNavItem({
    required this.icon,
    required this.selectedIcon,
    required this.label,
    required this.selected,
    required this.onTap,
    this.badgeCount = 0,
  });

  final IconData icon;
  final IconData selectedIcon;
  final String label;
  final bool selected;
  final VoidCallback onTap;
  final int badgeCount;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 1.5),
      child: Material(
        color: selected ? palette.accentSoft : Colors.transparent,
        borderRadius: BorderRadius.circular(9),
        child: InkWell(
          onTap: onTap,
          hoverColor: palette.sidebarHover,
          borderRadius: BorderRadius.circular(9),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
            child: Row(
              children: [
                Icon(
                  selected ? selectedIcon : icon,
                  size: 19,
                  color: selected ? palette.accent : palette.textSecondary,
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: Text(
                    label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 13,
                      fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
                      color: selected ? palette.accent : palette.textSecondary,
                    ),
                  ),
                ),
                if (badgeCount > 0)
                  Container(
                    constraints: const BoxConstraints(minWidth: 20, minHeight: 18),
                    padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 1),
                    decoration: BoxDecoration(
                      color: palette.confirm,
                      borderRadius: BorderRadius.circular(999),
                    ),
                    alignment: Alignment.center,
                    child: Text(
                      badgeCount > 99 ? '99+' : '$badgeCount',
                      style: TextStyle(
                        fontSize: 10.5,
                        fontWeight: FontWeight.w700,
                        color: palette.confirmInk,
                      ),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}

class _MobileNavBar extends StatelessWidget {
  const _MobileNavBar({
    required this.controller,
    required this.onSelect,
  });

  final AppController controller;
  final ValueChanged<int> onSelect;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    final strings = controller.strings;
    final waiting = controller.waitingCount;

    return Container(
      decoration: BoxDecoration(
        color: palette.surface,
        border: Border(top: BorderSide(color: palette.border)),
      ),
      child: NavigationBar(
        selectedIndex: controller.mobileNavIndex.clamp(0, 3),
        onDestinationSelected: onSelect,
        destinations: [
          NavigationDestination(
            icon: const Icon(Icons.chat_bubble_outline_rounded),
            selectedIcon: const Icon(Icons.chat_bubble_rounded),
            label: strings.navChats,
          ),
          NavigationDestination(
            icon: Badge(
              isLabelVisible: waiting > 0,
              backgroundColor: palette.confirm,
              textColor: palette.confirmInk,
              label: Text(waiting > 99 ? '99+' : '$waiting'),
              child: const Icon(Icons.notifications_none_rounded),
            ),
            selectedIcon: Badge(
              isLabelVisible: waiting > 0,
              backgroundColor: palette.confirm,
              textColor: palette.confirmInk,
              label: Text(waiting > 99 ? '99+' : '$waiting'),
              child: const Icon(Icons.notifications_rounded),
            ),
            label: strings.navActivity,
          ),
          NavigationDestination(
            icon: const Icon(Icons.hub_outlined),
            selectedIcon: const Icon(Icons.hub_rounded),
            label: strings.navTeam,
          ),
          NavigationDestination(
            icon: const Icon(Icons.settings_outlined),
            selectedIcon: const Icon(Icons.settings_rounded),
            label: strings.navSettings,
          ),
        ],
      ),
    );
  }
}

class _ToastOverlay extends StatelessWidget {
  const _ToastOverlay({
    required this.controller,
    required this.isDesktop,
  });

  final AppController controller;
  final bool isDesktop;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    final isDark = Theme.of(context).brightness == Brightness.dark;
    final items = controller.toasts;

    final stack = Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment:
          isDesktop ? CrossAxisAlignment.end : CrossAxisAlignment.stretch,
      children: [
        for (var i = 0; i < items.length; i++) ...[
          if (i > 0) const SizedBox(height: 8),
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 360),
            child: Material(
              elevation: 4,
              shadowColor: Colors.black.withValues(alpha: 0.18),
              color: items[i].isError
                  ? palette.errSoft
                  : (isDark
                      ? const Color(0xFF262629)
                      : const Color(0xFF1F2937)),
              borderRadius: BorderRadius.circular(11),
              child: Container(
                padding: const EdgeInsets.fromLTRB(12, 9, 6, 9),
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(11),
                  border: Border.all(
                    color: items[i].isError
                        ? palette.err.withValues(alpha: 0.4)
                        : Colors.transparent,
                  ),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Icon(
                      items[i].isError
                          ? Icons.error_outline_rounded
                          : Icons.check_circle_outline_rounded,
                      size: 16,
                      color: items[i].isError
                          ? palette.err
                          : palette.ok,
                    ),
                    const SizedBox(width: 8),
                    Flexible(
                      child: Text(
                        items[i].text,
                        style: TextStyle(
                          fontSize: 12.5,
                          fontWeight: FontWeight.w500,
                          color: items[i].isError
                              ? palette.err
                              : Colors.white,
                        ),
                      ),
                    ),
                    const SizedBox(width: 4),
                    IconButton(
                      visualDensity: VisualDensity.compact,
                      constraints: const BoxConstraints(
                        minWidth: 28,
                        minHeight: 28,
                      ),
                      padding: EdgeInsets.zero,
                      onPressed: () => controller.dismissToast(items[i].id),
                      icon: Icon(
                        Icons.close_rounded,
                        size: 15,
                        color: items[i].isError
                            ? palette.err
                            : Colors.white70,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ],
      ],
    );

    if (isDesktop) {
      return Positioned(
        right: 20,
        bottom: 20,
        child: SafeArea(child: stack),
      );
    }
    return Positioned(
      left: 16,
      right: 16,
      bottom: 84,
      child: SafeArea(child: stack),
    );
  }
}
