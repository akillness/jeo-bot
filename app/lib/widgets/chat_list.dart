import 'package:flutter/material.dart';

import '../models/models.dart';
import '../state/app_controller.dart';
import '../theme/jeobts_theme.dart';
import 'bot_avatar.dart';

enum _ChatFilter { all, bots, groups, channels }

/// Searchable, filterable list of bots, group rooms, and connected channels.
class ChatList extends StatefulWidget {
  const ChatList({
    super.key,
    required this.controller,
    this.searchFocusNode,
    this.onTargetSelected,
  });

  final AppController controller;
  final FocusNode? searchFocusNode;
  final ValueChanged<ChatTarget>? onTargetSelected;

  @override
  State<ChatList> createState() => _ChatListState();
}

class _ChatListState extends State<ChatList> {
  final TextEditingController _searchController = TextEditingController();
  _ChatFilter _filter = _ChatFilter.all;

  @override
  void dispose() {
    _searchController.dispose();
    super.dispose();
  }

  List<ChatTarget> _filteredTargets() {
    final query = _searchController.text.trim().toLowerCase();
    final items = widget.controller.chatTargets.where((target) {
      switch (_filter) {
        case _ChatFilter.bots:
          if (target.kind != ChatTargetKind.bot) return false;
          break;
        case _ChatFilter.groups:
          if (target.kind != ChatTargetKind.room) return false;
          break;
        case _ChatFilter.channels:
          if (target.kind != ChatTargetKind.channel) return false;
          break;
        case _ChatFilter.all:
          break;
      }
      if (query.isEmpty) return true;
      if (target.title.toLowerCase().contains(query)) return true;
      if (target.subtitle.toLowerCase().contains(query)) return true;
      if (target.botSlug.toLowerCase().contains(query)) return true;
      final bot = widget.controller.botBySlug(
        target.botSlug.isNotEmpty ? target.botSlug : target.id,
      );
      if (bot != null) {
        if (bot.name.toLowerCase().contains(query)) return true;
        if (bot.koreanName.toLowerCase().contains(query)) return true;
        if (bot.description.toLowerCase().contains(query)) return true;
      }
      return false;
    }).toList();

    // Waiting confirmations always bubble to the top while keeping relative order.
    final indexed = items.asMap().entries.toList();
    indexed.sort((a, b) {
      final aw = a.value.waitingCount > 0 ? 0 : 1;
      final bw = b.value.waitingCount > 0 ? 0 : 1;
      if (aw != bw) return aw.compareTo(bw);
      if (aw == 0) {
        final cmp = b.value.waitingCount.compareTo(a.value.waitingCount);
        if (cmp != 0) return cmp;
      }
      return a.key.compareTo(b.key);
    });
    return indexed.map((e) => e.value).toList(growable: false);
  }

  @override
  Widget build(BuildContext context) {
    final c = widget.controller;
    final strings = c.strings;
    final palette = context.palette;
    final compact = c.compactDensity;
    final targets = _filteredTargets();
    final active = c.activeTarget;

    return Column(
      children: [
        Padding(
          padding: EdgeInsets.fromLTRB(
            compact ? 10 : 12,
            compact ? 8 : 10,
            compact ? 10 : 12,
            compact ? 6 : 8,
          ),
          child: TextField(
            controller: _searchController,
            focusNode: widget.searchFocusNode,
            onChanged: (_) => setState(() {}),
            textInputAction: TextInputAction.search,
            style: TextStyle(fontSize: compact ? 13 : 13.5, color: palette.text),
            decoration: InputDecoration(
              hintText: strings.searchChats,
              hintStyle: TextStyle(
                fontSize: compact ? 12.5 : 13,
                color: palette.textMuted,
              ),
              prefixIcon: Icon(
                Icons.search_rounded,
                size: 18,
                color: palette.textMuted,
              ),
              suffixIcon: _searchController.text.isEmpty
                  ? null
                  : IconButton(
                      onPressed: () {
                        _searchController.clear();
                        setState(() {});
                      },
                      icon: Icon(
                        Icons.close_rounded,
                        size: 16,
                        color: palette.textMuted,
                      ),
                    ),
              isDense: true,
              contentPadding: EdgeInsets.symmetric(
                horizontal: 10,
                vertical: compact ? 8 : 10,
              ),
              fillColor: palette.surface,
            ),
          ),
        ),

        // Filter pills
        SizedBox(
          height: compact ? 32 : 34,
          child: ListView(
            scrollDirection: Axis.horizontal,
            padding: EdgeInsets.symmetric(horizontal: compact ? 10 : 12),
            children: [
              _FilterPill(
                label: strings.filterAll,
                selected: _filter == _ChatFilter.all,
                onTap: () => setState(() => _filter = _ChatFilter.all),
              ),
              const SizedBox(width: 6),
              _FilterPill(
                label: strings.filterBots,
                selected: _filter == _ChatFilter.bots,
                onTap: () => setState(() => _filter = _ChatFilter.bots),
              ),
              const SizedBox(width: 6),
              _FilterPill(
                label: strings.filterGroups,
                selected: _filter == _ChatFilter.groups,
                onTap: () => setState(() => _filter = _ChatFilter.groups),
              ),
              const SizedBox(width: 6),
              _FilterPill(
                label: strings.filterChannels,
                selected: _filter == _ChatFilter.channels,
                onTap: () => setState(() => _filter = _ChatFilter.channels),
              ),
            ],
          ),
        ),
        SizedBox(height: compact ? 6 : 8),

        // List rows
        Expanded(
          child: targets.isEmpty
              ? Center(
                  child: Padding(
                    padding: const EdgeInsets.all(24),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(
                          Icons.chat_bubble_outline_rounded,
                          size: 28,
                          color: palette.textMuted.withValues(alpha: 0.7),
                        ),
                        const SizedBox(height: 8),
                        Text(
                          strings.noChatsFound,
                          textAlign: TextAlign.center,
                          style: TextStyle(
                            fontSize: 13,
                            color: palette.textMuted,
                          ),
                        ),
                      ],
                    ),
                  ),
                )
              : ListView.builder(
                  padding: EdgeInsets.symmetric(
                    horizontal: compact ? 6 : 8,
                    vertical: 2,
                  ),
                  itemCount: targets.length,
                  itemBuilder: (context, index) {
                    final target = targets[index];
                    final isSelected = active == target;
                    return _ChatRow(
                      controller: c,
                      target: target,
                      selected: isSelected,
                      compact: compact,
                      onTap: () {
                        c.selectTarget(target);
                        widget.onTargetSelected?.call(target);
                      },
                    );
                  },
                ),
        ),
      ],
    );
  }
}

class _FilterPill extends StatelessWidget {
  const _FilterPill({
    required this.label,
    required this.selected,
    required this.onTap,
  });

  final String label;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    return Material(
      color: selected ? palette.accentSoft : palette.surface,
      borderRadius: BorderRadius.circular(999),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(999),
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 11, vertical: 5),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(999),
            border: Border.all(
              color: selected
                  ? palette.accent.withValues(alpha: 0.4)
                  : palette.border,
            ),
          ),
          alignment: Alignment.center,
          child: Text(
            label,
            style: TextStyle(
              fontSize: 12,
              fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
              color: selected ? palette.accent : palette.textSecondary,
            ),
          ),
        ),
      ),
    );
  }
}

class _ChatRow extends StatelessWidget {
  const _ChatRow({
    required this.controller,
    required this.target,
    required this.selected,
    required this.compact,
    required this.onTap,
  });

  final AppController controller;
  final ChatTarget target;
  final bool selected;
  final bool compact;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    final strings = controller.strings;
    final bot = target.kind == ChatTargetKind.bot
        ? controller.botBySlug(
            target.botSlug.isNotEmpty ? target.botSlug : target.id,
          )
        : null;
    final channel = target.kind == ChatTargetKind.channel
        ? controller.channelByName(target.id)
        : null;

    final avatarSize = compact ? 36.0 : 40.0;
    Widget leading;
    if (target.kind == ChatTargetKind.bot) {
      leading = BotAvatar(
        bot: bot,
        avatarId: target.avatar.isNotEmpty ? target.avatar : bot?.avatarId,
        label: target.title,
        size: avatarSize,
        showOnlineDot: true,
        isPaused: bot?.paused ?? false,
      );
    } else if (target.kind == ChatTargetKind.room) {
      leading = Container(
        width: avatarSize,
        height: avatarSize,
        decoration: BoxDecoration(
          color: palette.accentSoft,
          borderRadius: BorderRadius.circular(12),
          border: Border.all(color: palette.accent.withValues(alpha: 0.2)),
        ),
        alignment: Alignment.center,
        child: Icon(
          Icons.groups_rounded,
          size: avatarSize * 0.52,
          color: palette.accent,
        ),
      );
    } else {
      final isDiscord = channel?.kind.toLowerCase() == 'discord';
      final fg = isDiscord ? palette.discordFg : palette.slackFg;
      final bg = isDiscord ? palette.discordSoft : palette.slackSoft;
      leading = Container(
        width: avatarSize,
        height: avatarSize,
        decoration: BoxDecoration(
          color: bg,
          borderRadius: BorderRadius.circular(12),
          border: Border.all(color: fg.withValues(alpha: 0.22)),
        ),
        alignment: Alignment.center,
        child: Icon(
          Icons.tag_rounded,
          size: avatarSize * 0.5,
          color: fg,
        ),
      );
    }

    final snippet = target.subtitle.isNotEmpty
        ? target.subtitle
        : (bot?.description.isNotEmpty == true
            ? bot!.description
            : (target.kind == ChatTargetKind.room
                ? strings.groupLabel
                : (target.kind == ChatTargetKind.channel
                    ? strings.channelLabel
                    : strings.statusReady)));

    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 1.5),
      child: Material(
        color: selected ? palette.accentSoft : Colors.transparent,
        borderRadius: BorderRadius.circular(compact ? 8 : 10),
        child: InkWell(
          onTap: onTap,
          hoverColor: palette.sidebarHover,
          borderRadius: BorderRadius.circular(compact ? 8 : 10),
          child: Container(
            padding: EdgeInsets.symmetric(
              horizontal: compact ? 8 : 10,
              vertical: compact ? 7 : 9,
            ),
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(compact ? 8 : 10),
              border: Border.all(
                color: selected
                    ? palette.accent.withValues(alpha: 0.26)
                    : Colors.transparent,
              ),
            ),
            child: Row(
              children: [
                leading,
                const SizedBox(width: 10),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Row(
                        children: [
                          Flexible(
                            child: Text(
                              target.title,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: TextStyle(
                                fontSize: compact ? 13 : 13.5,
                                fontWeight: selected || target.waitingCount > 0
                                    ? FontWeight.w700
                                    : FontWeight.w600,
                                color: palette.text,
                                letterSpacing: -0.1,
                              ),
                            ),
                          ),
                          if (target.isHost) ...[
                            const SizedBox(width: 5),
                            Container(
                              padding: const EdgeInsets.symmetric(
                                horizontal: 5,
                                vertical: 1.5,
                              ),
                              decoration: BoxDecoration(
                                color: palette.jeoPeach,
                                borderRadius: BorderRadius.circular(5),
                              ),
                              child: Text(
                                strings.leadsTeam,
                                style: TextStyle(
                                  fontSize: 9.5,
                                  fontWeight: FontWeight.w700,
                                  color: palette.confirm,
                                ),
                              ),
                            ),
                          ] else if (bot?.paused == true) ...[
                            const SizedBox(width: 5),
                            Container(
                              padding: const EdgeInsets.symmetric(
                                horizontal: 5,
                                vertical: 1.5,
                              ),
                              decoration: BoxDecoration(
                                color: palette.surface2,
                                borderRadius: BorderRadius.circular(5),
                                border: Border.all(color: palette.border),
                              ),
                              child: Text(
                                strings.botPaused,
                                style: TextStyle(
                                  fontSize: 9.5,
                                  fontWeight: FontWeight.w600,
                                  color: palette.textMuted,
                                ),
                              ),
                            ),
                          ],
                        ],
                      ),
                      const SizedBox(height: 2),
                      Text(
                        snippet,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          fontSize: compact ? 11.5 : 12,
                          color: target.waitingCount > 0
                              ? palette.confirm
                              : palette.textMuted,
                          fontWeight: target.waitingCount > 0
                              ? FontWeight.w500
                              : FontWeight.w400,
                        ),
                      ),
                    ],
                  ),
                ),
                const SizedBox(width: 8),
                if (target.waitingCount > 0)
                  Container(
                    constraints: const BoxConstraints(minWidth: 20, minHeight: 20),
                    padding: const EdgeInsets.symmetric(
                      horizontal: 6,
                      vertical: 2,
                    ),
                    decoration: BoxDecoration(
                      color: palette.confirm,
                      borderRadius: BorderRadius.circular(999),
                    ),
                    alignment: Alignment.center,
                    child: Text(
                      target.waitingCount > 99 ? '99+' : '${target.waitingCount}',
                      style: TextStyle(
                        fontSize: 11,
                        fontWeight: FontWeight.w700,
                        color: palette.confirmInk,
                        height: 1.0,
                      ),
                    ),
                  )
                else if (target.hasUnread)
                  Container(
                    width: 8,
                    height: 8,
                    decoration: BoxDecoration(
                      color: palette.accent,
                      shape: BoxShape.circle,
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
