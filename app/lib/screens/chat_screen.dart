import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../l10n/strings.dart';
import '../models/models.dart';
import '../state/app_controller.dart';
import '../theme/jeobts_theme.dart';
import '../widgets/bot_avatar.dart';
import '../widgets/composer_bar.dart';
import '../widgets/confirm_card.dart';

/// Main conversation screen with centered stream, inline confirmations,
/// expandable multi-bot team run cards, live working indicator, and composer.
class ChatScreen extends StatefulWidget {
  const ChatScreen({
    super.key,
    required this.controller,
    this.showBackButton = false,
    this.onBack,
  });

  final AppController controller;
  final bool showBackButton;
  final VoidCallback? onBack;

  @override
  State<ChatScreen> createState() => _ChatScreenState();
}

class _ChatScreenState extends State<ChatScreen> {
  final ScrollController _scrollController = ScrollController();
  int _lastMessageCount = 0;
  int _lastContentSignature = 0;
  String? _lastTargetKey;

  @override
  void initState() {
    super.initState();
    _syncScrollSnapshot();
  }

  @override
  void didUpdateWidget(covariant ChatScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    _checkAutoScroll();
  }

  @override
  void dispose() {
    _scrollController.dispose();
    super.dispose();
  }

  int _computeSignature(List<TaskItem> messages) {
    if (messages.isEmpty) return 0;
    final last = messages.last;
    return Object.hash(
      messages.length,
      last.id,
      last.state,
      last.output.length,
      last.error.length,
      last.teamParts.length,
    );
  }

  void _syncScrollSnapshot() {
    final target = widget.controller.activeTarget;
    final messages = widget.controller.activeMessages;
    _lastTargetKey = target?.key;
    _lastMessageCount = messages.length;
    _lastContentSignature = _computeSignature(messages);
  }

  void _checkAutoScroll() {
    final target = widget.controller.activeTarget;
    final messages = widget.controller.activeMessages;
    final key = target?.key;
    final sig = _computeSignature(messages);
    final changedTarget = key != _lastTargetKey;
    final addedMessage = messages.length > _lastMessageCount;
    final contentChanged = sig != _lastContentSignature;

    _lastTargetKey = key;
    _lastMessageCount = messages.length;
    _lastContentSignature = sig;

    if (!changedTarget && !addedMessage && !contentChanged) return;

    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!_scrollController.hasClients) return;
      final pos = _scrollController.position;
      final distanceToBottom = pos.maxScrollExtent - pos.pixels;
      if (changedTarget || addedMessage || distanceToBottom < 140) {
        _scrollController.animateTo(
          pos.maxScrollExtent,
          duration: Duration(milliseconds: changedTarget ? 180 : 260),
          curve: Curves.easeOutCubic,
        );
      }
    });
  }

  Future<void> _showAboutSheet(
    BuildContext context,
    ChatTarget target,
    BotInfo? bot,
  ) async {
    final palette = context.palette;
    final strings = widget.controller.strings;
    final room = target.kind == ChatTargetKind.room
        ? widget.controller.roomById(target.id)
        : null;
    final channel = target.kind == ChatTargetKind.channel
        ? widget.controller.channelByName(target.id)
        : null;

    await showModalBottomSheet<void>(
      context: context,
      useSafeArea: true,
      backgroundColor: palette.surface,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(18)),
      ),
      builder: (sheetCtx) {
        return SingleChildScrollView(
          padding: const EdgeInsets.fromLTRB(20, 12, 20, 24),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Center(
                child: Container(
                  width: 36,
                  height: 4,
                  decoration: BoxDecoration(
                    color: palette.borderStrong,
                    borderRadius: BorderRadius.circular(999),
                  ),
                ),
              ),
              const SizedBox(height: 16),
              Row(
                children: [
                  if (target.kind == ChatTargetKind.bot)
                    BotAvatar(
                      bot: bot,
                      avatarId: target.avatar,
                      label: target.title,
                      size: 52,
                      showOnlineDot: true,
                    )
                  else
                    Container(
                      width: 52,
                      height: 52,
                      decoration: BoxDecoration(
                        color: target.kind == ChatTargetKind.room
                            ? palette.accentSoft
                            : (channel?.kind == 'discord'
                                ? palette.discordSoft
                                : palette.slackSoft),
                        borderRadius: BorderRadius.circular(14),
                      ),
                      alignment: Alignment.center,
                      child: Icon(
                        target.kind == ChatTargetKind.room
                            ? Icons.groups_rounded
                            : Icons.tag_rounded,
                        color: target.kind == ChatTargetKind.room
                            ? palette.accent
                            : (channel?.kind == 'discord'
                                ? palette.discordFg
                                : palette.slackFg),
                        size: 26,
                      ),
                    ),
                  const SizedBox(width: 14),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Row(
                          children: [
                            Flexible(
                              child: Text(
                                target.title,
                                style: TextStyle(
                                  fontSize: 18,
                                  fontWeight: FontWeight.w700,
                                  color: palette.text,
                                ),
                              ),
                            ),
                            if (target.isHost) ...[
                              const SizedBox(width: 6),
                              Container(
                                padding: const EdgeInsets.symmetric(
                                  horizontal: 6,
                                  vertical: 2,
                                ),
                                decoration: BoxDecoration(
                                  color: palette.jeoPeach,
                                  borderRadius: BorderRadius.circular(6),
                                ),
                                child: Text(
                                  strings.leadsTeam,
                                  style: TextStyle(
                                    fontSize: 10.5,
                                    fontWeight: FontWeight.w700,
                                    color: palette.confirm,
                                  ),
                                ),
                              ),
                            ],
                          ],
                        ),
                        if (bot != null)
                          Text(
                            '@${bot.slug}${bot.koreanName.isNotEmpty && !strings.isKo ? ' · ${bot.koreanName}' : (bot.name.isNotEmpty && strings.isKo && bot.name != target.title ? ' · ${bot.name}' : '')}',
                            style: TextStyle(
                              fontSize: 12.5,
                              color: palette.textMuted,
                            ),
                          ),
                      ],
                    ),
                  ),
                ],
              ),
              if (bot != null && bot.description.isNotEmpty) ...[
                const SizedBox(height: 14),
                Text(
                  bot.description,
                  style: TextStyle(
                    fontSize: 13.5,
                    height: 1.5,
                    color: palette.textSecondary,
                  ),
                ),
              ],
              const SizedBox(height: 16),
              Divider(color: palette.border),
              const SizedBox(height: 12),
              if (bot != null) ...[
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    _InfoPill(
                      icon: Icons.lock_outline_rounded,
                      label: strings.accessLabel(bot.access),
                      tint: bot.access == 'readonly'
                          ? palette.ok
                          : palette.confirm,
                    ),
                    _InfoPill(
                      icon: Icons.auto_awesome_outlined,
                      label: bot.model == 'auto'
                          ? strings.modelAuto
                          : bot.model,
                    ),
                    _InfoPill(
                      icon: Icons.psychology_outlined,
                      label: strings.thinkingLevelLabel(bot.thinking),
                    ),
                    if (bot.paused)
                      _InfoPill(
                        icon: Icons.pause_circle_outline_rounded,
                        label: strings.botPaused,
                        tint: palette.warn,
                      ),
                  ],
                ),
                if (bot.workspace.isNotEmpty) ...[
                  const SizedBox(height: 12),
                  _InfoRow(
                    label: strings.confirmFolder,
                    value: bot.workspace,
                  ),
                ],
              ] else if (room != null) ...[
                Text(
                  '${strings.rosterTitle} (${room.members.length})',
                  style: TextStyle(
                    fontSize: 12.5,
                    fontWeight: FontWeight.w600,
                    color: palette.textSecondary,
                  ),
                ),
                const SizedBox(height: 8),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: room.members.map((slug) {
                    final member = widget.controller.botBySlug(slug);
                    return Chip(
                      avatar: BotAvatar(bot: member, size: 22),
                      label: Text(member?.displayName(strings.lang) ?? slug),
                    );
                  }).toList(),
                ),
              ] else if (channel != null) ...[
                _InfoRow(label: strings.channelLabel, value: channel.kind),
                _InfoRow(label: 'Bot', value: '@${channel.botSlug}'),
                _InfoRow(
                  label: strings.isKo ? '상태' : 'Status',
                  value: channel.listening
                      ? strings.statusReady
                      : (channel.connected
                          ? (strings.isKo ? '연결됨' : 'Connected')
                          : (strings.isKo ? '오프라인' : 'Offline')),
                ),
              ],
              const SizedBox(height: 18),
              Align(
                alignment: Alignment.centerRight,
                child: TextButton(
                  onPressed: () => Navigator.of(sheetCtx).pop(),
                  child: Text(strings.closeLabel()),
                ),
              ),
            ],
          ),
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final c = widget.controller;
    final palette = context.palette;
    final strings = c.strings;
    final compact = c.compactDensity;
    final target = c.activeTarget;

    // Trigger auto-scroll checks on rebuild driven by ListenableBuilder.
    _checkAutoScroll();

    if (target == null) {
      return Container(
        color: palette.bg,
        child: Center(
          child: Padding(
            padding: const EdgeInsets.all(24),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                ClipRRect(
                  borderRadius: BorderRadius.circular(20),
                  child: Image.asset(
                    'assets/art/hello.webp',
                    width: 180,
                    height: 140,
                    fit: BoxFit.contain,
                    errorBuilder: (_, __, ___) => Icon(
                      Icons.chat_bubble_outline_rounded,
                      size: 48,
                      color: palette.textMuted,
                    ),
                  ),
                ),
                const SizedBox(height: 14),
                Text(
                  strings.selectChatPrompt,
                  style: TextStyle(
                    fontSize: 15,
                    fontWeight: FontWeight.w500,
                    color: palette.textMuted,
                  ),
                ),
              ],
            ),
          ),
        ),
      );
    }

    final messages = c.activeMessages;
    final bot = target.kind == ChatTargetKind.bot
        ? c.botBySlug(target.botSlug.isNotEmpty ? target.botSlug : target.id)
        : null;
    final channel = target.kind == ChatTargetKind.channel
        ? c.channelByName(target.id)
        : null;

    final hasWaiting = messages.any((m) => m.isWaiting);
    final hasWorking = messages.any((m) => m.isRunning || m.isQueued);
    final Color statusColor;
    final String statusText;
    if (hasWaiting) {
      statusColor = palette.confirm;
      statusText = strings.statusWaiting;
    } else if (hasWorking) {
      statusColor = palette.accent;
      statusText = strings.statusWorking;
    } else if (bot?.paused == true) {
      statusColor = palette.textMuted;
      statusText = strings.botPaused;
    } else {
      statusColor = palette.ok;
      statusText = strings.statusReady;
    }

    return Container(
      color: palette.bg,
      child: Column(
        children: [
          // Header
          Container(
            padding: EdgeInsets.symmetric(
              horizontal: compact ? 8 : 12,
              vertical: compact ? 8 : 10,
            ),
            decoration: BoxDecoration(
              color: palette.surface,
              border: Border(bottom: BorderSide(color: palette.border)),
            ),
            child: Row(
              children: [
                if (widget.showBackButton) ...[
                  IconButton(
                    tooltip: MaterialLocalizations.of(context).backButtonTooltip,
                    onPressed: widget.onBack ?? () => Navigator.of(context).maybePop(),
                    icon: const Icon(Icons.arrow_back_rounded, size: 21),
                  ),
                  const SizedBox(width: 2),
                ],
                if (target.kind == ChatTargetKind.bot)
                  BotAvatar(
                    bot: bot,
                    avatarId: target.avatar,
                    label: target.title,
                    size: compact ? 34 : 38,
                    showOnlineDot: true,
                    isPaused: bot?.paused ?? false,
                  )
                else if (target.kind == ChatTargetKind.room)
                  Container(
                    width: compact ? 34 : 38,
                    height: compact ? 34 : 38,
                    decoration: BoxDecoration(
                      color: palette.accentSoft,
                      borderRadius: BorderRadius.circular(11),
                    ),
                    alignment: Alignment.center,
                    child: Icon(
                      Icons.groups_rounded,
                      size: 20,
                      color: palette.accent,
                    ),
                  )
                else
                  Container(
                    width: compact ? 34 : 38,
                    height: compact ? 34 : 38,
                    decoration: BoxDecoration(
                      color: channel?.kind == 'discord'
                          ? palette.discordSoft
                          : palette.slackSoft,
                      borderRadius: BorderRadius.circular(11),
                    ),
                    alignment: Alignment.center,
                    child: Icon(
                      Icons.tag_rounded,
                      size: 20,
                      color: channel?.kind == 'discord'
                          ? palette.discordFg
                          : palette.slackFg,
                    ),
                  ),
                const SizedBox(width: 10),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    mainAxisSize: MainAxisSize.min,
                    children: [
                      Text(
                        target.title,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(
                          fontSize: compact ? 14.5 : 15.5,
                          fontWeight: FontWeight.w700,
                          color: palette.text,
                          letterSpacing: -0.2,
                        ),
                      ),
                      const SizedBox(height: 1),
                      Row(
                        children: [
                          Container(
                            width: 7,
                            height: 7,
                            decoration: BoxDecoration(
                              color: statusColor,
                              shape: BoxShape.circle,
                            ),
                          ),
                          const SizedBox(width: 5),
                          Flexible(
                            child: Text(
                              statusText,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: TextStyle(
                                fontSize: 12,
                                color: hasWaiting
                                    ? palette.confirm
                                    : (hasWorking
                                        ? palette.accent
                                        : palette.textMuted),
                                fontWeight: (hasWaiting || hasWorking)
                                    ? FontWeight.w600
                                    : FontWeight.w400,
                              ),
                            ),
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
                IconButton(
                  tooltip: strings.newConversation,
                  onPressed: () => c.startNewConversation(),
                  icon: Icon(
                    Icons.edit_note_rounded,
                    size: 22,
                    color: palette.textSecondary,
                  ),
                ),
                IconButton(
                  tooltip: strings.aboutBot,
                  onPressed: () => _showAboutSheet(context, target, bot),
                  icon: Icon(
                    Icons.info_outline_rounded,
                    size: 20,
                    color: palette.textSecondary,
                  ),
                ),
              ],
            ),
          ),

          // Message stream
          Expanded(
            child: messages.isEmpty
                ? _EmptyConversationState(
                    target: target,
                    strings: strings,
                    onStarterTap: (prompt) => c.sendMessage(prompt),
                  )
                : LayoutBuilder(
                    builder: (context, constraints) {
                      final hPad = constraints.maxWidth >= 600 ? 20.0 : 12.0;
                      return ListView.builder(
                        controller: _scrollController,
                        padding: EdgeInsets.symmetric(
                          horizontal: hPad,
                          vertical: compact ? 12 : 18,
                        ),
                        itemCount: messages.length,
                        itemBuilder: (context, index) {
                          final task = messages[index];
                          return Center(
                            child: ConstrainedBox(
                              constraints: const BoxConstraints(maxWidth: 760),
                              child: Padding(
                                padding: EdgeInsets.only(
                                  bottom: compact ? 12 : 18,
                                ),
                                child: _TaskTurnItem(
                                  controller: c,
                                  task: task,
                                  compact: compact,
                                ),
                              ),
                            ),
                          );
                        },
                      );
                    },
                  ),
          ),

          // Composer bar
          ComposerBar(controller: c),
        ],
      ),
    );
  }
}

class _EmptyConversationState extends StatelessWidget {
  const _EmptyConversationState({
    required this.target,
    required this.strings,
    required this.onStarterTap,
  });

  final ChatTarget target;
  final AppStrings strings;
  final ValueChanged<String> onStarterTap;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    final isKo = strings.isKo;
    final starters = isKo
        ? [
            '오늘 해야 할 일을 정리해줘',
            '팀 봇들이 각각 어떤 일을 할 수 있어?',
            '프로젝트 구조를 빠르게 점검해줘',
          ]
        : [
            'Summarize what this team can help with',
            'Help me plan today’s top 3 tasks',
            'Check a project folder in dry-run mode',
          ];

    return Center(
      child: SingleChildScrollView(
        padding: const EdgeInsets.all(24),
        child: ConstrainedBox(
          constraints: const BoxConstraints(maxWidth: 460),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                padding: const EdgeInsets.all(10),
                decoration: BoxDecoration(
                  color: palette.surface,
                  borderRadius: BorderRadius.circular(24),
                  border: Border.all(color: palette.border),
                ),
                child: ClipRRect(
                  borderRadius: BorderRadius.circular(16),
                  child: Image.asset(
                    'assets/art/hello.webp',
                    width: 176,
                    height: 132,
                    fit: BoxFit.contain,
                    errorBuilder: (_, __, ___) => Icon(
                      Icons.waving_hand_outlined,
                      size: 48,
                      color: palette.accent,
                    ),
                  ),
                ),
              ),
              const SizedBox(height: 16),
              Text(
                strings.emptyChatTitle,
                style: TextStyle(
                  fontSize: 18,
                  fontWeight: FontWeight.w700,
                  color: palette.text,
                  letterSpacing: -0.2,
                ),
              ),
              const SizedBox(height: 6),
              Text(
                strings.emptyChatSubtitle,
                textAlign: TextAlign.center,
                style: TextStyle(
                  fontSize: 13.5,
                  height: 1.45,
                  color: palette.textMuted,
                ),
              ),
              const SizedBox(height: 18),
              Wrap(
                alignment: WrapAlignment.center,
                spacing: 8,
                runSpacing: 8,
                children: starters.map((prompt) {
                  return ActionChip(
                    label: Text(
                      prompt,
                      style: TextStyle(
                        fontSize: 12.5,
                        color: palette.textSecondary,
                      ),
                    ),
                    backgroundColor: palette.surface,
                    side: BorderSide(color: palette.border),
                    onPressed: () => onStarterTap(prompt),
                  );
                }).toList(),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _TaskTurnItem extends StatelessWidget {
  const _TaskTurnItem({
    required this.controller,
    required this.task,
    required this.compact,
  });

  final AppController controller;
  final TaskItem task;
  final bool compact;

  String _formatDuration(int ms) {
    if (ms <= 0) return '';
    if (ms < 1000) return '${ms}ms';
    final secs = ms / 1000.0;
    if (secs < 60) return '${secs.toStringAsFixed(1)}s';
    final mins = secs ~/ 60;
    final rem = (secs % 60).round();
    return '${mins}m ${rem}s';
  }

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    final strings = controller.strings;
    final bot = controller.botBySlug(task.botSlug);
    final botName = bot?.displayName(strings.lang) ?? task.botSlug;
    final isSubmitting = controller.pendingConfirmIds.contains(task.id);

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        // User message bubble
        if (task.prompt.isNotEmpty)
          Align(
            alignment: Alignment.centerRight,
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 560),
              child: Container(
                padding: EdgeInsets.symmetric(
                  horizontal: compact ? 12 : 15,
                  vertical: compact ? 9 : 11,
                ),
                decoration: BoxDecoration(
                  color: palette.accentSoft,
                  borderRadius: const BorderRadius.only(
                    topLeft: Radius.circular(16),
                    topRight: Radius.circular(16),
                    bottomLeft: Radius.circular(16),
                    bottomRight: Radius.circular(4),
                  ),
                  border: Border.all(
                    color: palette.accent.withValues(alpha: 0.22),
                  ),
                ),
                child: SelectableText(
                  task.prompt,
                  style: TextStyle(
                    fontSize: compact ? 13.5 : 14,
                    height: 1.45,
                    color: palette.text,
                  ),
                ),
              ),
            ),
          ),

        SizedBox(height: compact ? 8 : 10),

        // Inline confirmation card
        if (task.isWaiting)
          ConfirmCardView(
            task: task,
            bot: bot,
            strings: strings,
            compact: compact,
            isSubmitting: isSubmitting,
            onChoose: (idx) => controller.confirmTask(task.id, idx),
          )
        else ...[
          // Team run collapsible card
          if (task.isTeamRun) ...[
            _TeamRunCard(
              controller: controller,
              parts: task.teamParts,
              compact: compact,
            ),
            const SizedBox(height: 8),
          ],

          // Working indicator bubble
          if (task.isRunning || task.isQueued)
            Align(
              alignment: Alignment.centerLeft,
              child: Container(
                padding: EdgeInsets.symmetric(
                  horizontal: compact ? 12 : 14,
                  vertical: compact ? 10 : 12,
                ),
                decoration: BoxDecoration(
                  color: palette.surface,
                  borderRadius: const BorderRadius.only(
                    topLeft: Radius.circular(16),
                    topRight: Radius.circular(16),
                    bottomRight: Radius.circular(16),
                    bottomLeft: Radius.circular(4),
                  ),
                  border: Border.all(color: palette.border),
                ),
                child: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    BotAvatar(bot: bot, label: botName, size: 24),
                    const SizedBox(width: 10),
                    SizedBox(
                      width: 14,
                      height: 14,
                      child: CircularProgressIndicator(
                        strokeWidth: 2,
                        color: palette.accent,
                      ),
                    ),
                    const SizedBox(width: 8),
                    Flexible(
                      child: Text(
                        task.isQueued
                            ? strings.taskStateLabel('queued')
                            : strings.statusWorking,
                        style: TextStyle(
                          fontSize: 13,
                          fontWeight: FontWeight.w500,
                          color: palette.textSecondary,
                        ),
                      ),
                    ),
                    const SizedBox(width: 12),
                    OutlinedButton.icon(
                      onPressed: () => controller.cancelTask(task.id),
                      style: OutlinedButton.styleFrom(
                        minimumSize: const Size(0, 30),
                        padding: const EdgeInsets.symmetric(
                          horizontal: 10,
                          vertical: 4,
                        ),
                        foregroundColor: palette.err,
                        side: BorderSide(
                          color: palette.err.withValues(alpha: 0.4),
                        ),
                      ),
                      icon: const Icon(Icons.stop_rounded, size: 15),
                      label: Text(
                        strings.stop,
                        style: const TextStyle(
                          fontSize: 12,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            )
          else if (task.output.isNotEmpty ||
              task.error.isNotEmpty ||
              task.isTerminal)
            Align(
              alignment: Alignment.centerLeft,
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 640),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Padding(
                      padding: const EdgeInsets.only(top: 2),
                      child: BotAvatar(
                        bot: bot,
                        label: botName,
                        size: compact ? 26 : 30,
                      ),
                    ),
                    const SizedBox(width: 9),
                    Expanded(
                      child: Container(
                        padding: EdgeInsets.fromLTRB(
                          compact ? 12 : 15,
                          compact ? 10 : 12,
                          compact ? 12 : 15,
                          compact ? 8 : 10,
                        ),
                        decoration: BoxDecoration(
                          color: palette.surface,
                          borderRadius: const BorderRadius.only(
                            topLeft: Radius.circular(4),
                            topRight: Radius.circular(16),
                            bottomRight: Radius.circular(16),
                            bottomLeft: Radius.circular(16),
                          ),
                          border: Border.all(color: palette.border),
                        ),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            // Bot name + state pills
                            Row(
                              children: [
                                Flexible(
                                  child: Text(
                                    botName,
                                    style: TextStyle(
                                      fontSize: 12,
                                      fontWeight: FontWeight.w700,
                                      color: palette.textSecondary,
                                    ),
                                    overflow: TextOverflow.ellipsis,
                                  ),
                                ),
                                if (task.dryRun) ...[
                                  const SizedBox(width: 6),
                                  Container(
                                    padding: const EdgeInsets.symmetric(
                                      horizontal: 6,
                                      vertical: 1.5,
                                    ),
                                    decoration: BoxDecoration(
                                      color: palette.accentSoft,
                                      borderRadius: BorderRadius.circular(5),
                                    ),
                                    child: Text(
                                      strings.dryRunBadge,
                                      style: TextStyle(
                                        fontSize: 10,
                                        fontWeight: FontWeight.w700,
                                        color: palette.accent,
                                      ),
                                    ),
                                  ),
                                ],
                                if (task.state == 'cancelled') ...[
                                  const SizedBox(width: 6),
                                  Container(
                                    padding: const EdgeInsets.symmetric(
                                      horizontal: 6,
                                      vertical: 1.5,
                                    ),
                                    decoration: BoxDecoration(
                                      color: palette.surface2,
                                      borderRadius: BorderRadius.circular(5),
                                      border: Border.all(color: palette.border),
                                    ),
                                    child: Text(
                                      strings.taskStateLabel('cancelled'),
                                      style: TextStyle(
                                        fontSize: 10,
                                        fontWeight: FontWeight.w600,
                                        color: palette.textMuted,
                                      ),
                                    ),
                                  ),
                                ],
                              ],
                            ),
                            if (task.output.isNotEmpty) ...[
                              const SizedBox(height: 6),
                              SelectableText(
                                task.output,
                                style: TextStyle(
                                  fontSize: compact ? 13.5 : 14,
                                  height: 1.5,
                                  color: palette.text,
                                ),
                              ),
                            ],
                            if (task.error.isNotEmpty) ...[
                              const SizedBox(height: 8),
                              Container(
                                width: double.infinity,
                                padding: const EdgeInsets.all(9),
                                decoration: BoxDecoration(
                                  color: palette.errSoft,
                                  borderRadius: BorderRadius.circular(8),
                                  border: Border.all(
                                    color: palette.err.withValues(alpha: 0.35),
                                  ),
                                ),
                                child: SelectableText(
                                  task.error,
                                  style: TextStyle(
                                    fontSize: 12.5,
                                    height: 1.4,
                                    color: palette.err,
                                  ),
                                ),
                              ),
                            ],
                            const SizedBox(height: 6),
                            Row(
                              children: [
                                Expanded(
                                  child: Wrap(
                                    spacing: 8,
                                    runSpacing: 2,
                                    children: [
                                      if (task.model.isNotEmpty)
                                        Text(
                                          task.model,
                                          style: TextStyle(
                                            fontSize: 11,
                                            color: palette.textMuted,
                                          ),
                                        ),
                                      if (task.thinking.isNotEmpty)
                                        Text(
                                          strings.thinkingLevelLabel(
                                            task.thinking,
                                          ),
                                          style: TextStyle(
                                            fontSize: 11,
                                            color: palette.textMuted,
                                          ),
                                        ),
                                      if (task.durationMs > 0)
                                        Text(
                                          _formatDuration(task.durationMs),
                                          style: TextStyle(
                                            fontSize: 11,
                                            color: palette.textMuted,
                                          ),
                                        ),
                                    ],
                                  ),
                                ),
                                if (task.output.isNotEmpty ||
                                    task.error.isNotEmpty)
                                  InkWell(
                                    onTap: () async {
                                      final text = task.output.isNotEmpty
                                          ? task.output
                                          : task.error;
                                      await Clipboard.setData(
                                        ClipboardData(text: text),
                                      );
                                      controller.showToast(strings.copiedToast);
                                    },
                                    borderRadius: BorderRadius.circular(6),
                                    child: Padding(
                                      padding: const EdgeInsets.symmetric(
                                        horizontal: 5,
                                        vertical: 3,
                                      ),
                                      child: Row(
                                        mainAxisSize: MainAxisSize.min,
                                        children: [
                                          Icon(
                                            Icons.copy_rounded,
                                            size: 13,
                                            color: palette.textMuted,
                                          ),
                                          const SizedBox(width: 3),
                                          Text(
                                            strings.copyText,
                                            style: TextStyle(
                                              fontSize: 11,
                                              color: palette.textMuted,
                                              fontWeight: FontWeight.w500,
                                            ),
                                          ),
                                        ],
                                      ),
                                    ),
                                  ),
                              ],
                            ),
                          ],
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ),
        ],
      ],
    );
  }
}

class _TeamRunCard extends StatefulWidget {
  const _TeamRunCard({
    required this.controller,
    required this.parts,
    required this.compact,
  });

  final AppController controller;
  final List<TeamPart> parts;
  final bool compact;

  @override
  State<_TeamRunCard> createState() => _TeamRunCardState();
}

class _TeamRunCardState extends State<_TeamRunCard> {
  bool _expanded = false;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    final strings = widget.controller.strings;
    final count = widget.parts.length;
    final previewParts = widget.parts.take(4).toList();

    return Container(
      margin: EdgeInsets.only(left: widget.compact ? 35 : 39),
      decoration: BoxDecoration(
        color: palette.surface,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: palette.border),
      ),
      clipBehavior: Clip.antiAlias,
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          InkWell(
            onTap: () => setState(() => _expanded = !_expanded),
            child: Padding(
              padding: EdgeInsets.symmetric(
                horizontal: widget.compact ? 10 : 12,
                vertical: widget.compact ? 8 : 10,
              ),
              child: Row(
                children: [
                  SizedBox(
                    width: (previewParts.length * 16.0 + 10).clamp(24.0, 74.0),
                    height: 24,
                    child: Stack(
                      children: [
                        for (var i = 0; i < previewParts.length; i++)
                          Positioned(
                            left: i * 15.0,
                            child: BotAvatar(
                              bot: widget.controller
                                  .botBySlug(previewParts[i].botSlug),
                              label: previewParts[i].botSlug,
                              size: 24,
                              borderColor: palette.surface,
                            ),
                          ),
                      ],
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      strings.isKo
                          ? '$count${strings.teamHelpedSuffix}'
                          : '$count ${strings.teamHelpedSuffix}',
                      style: TextStyle(
                        fontSize: 12.5,
                        fontWeight: FontWeight.w600,
                        color: palette.textSecondary,
                      ),
                    ),
                  ),
                  Icon(
                    _expanded
                        ? Icons.keyboard_arrow_up_rounded
                        : Icons.keyboard_arrow_down_rounded,
                    size: 18,
                    color: palette.textMuted,
                  ),
                ],
              ),
            ),
          ),
          if (_expanded) ...[
            Divider(color: palette.border, height: 1),
            Padding(
              padding: EdgeInsets.all(widget.compact ? 9 : 11),
              child: Column(
                children: [
                  for (var i = 0; i < widget.parts.length; i++) ...[
                    if (i > 0) const SizedBox(height: 8),
                    _TeamPartRow(
                      controller: widget.controller,
                      part: widget.parts[i],
                    ),
                  ],
                ],
              ),
            ),
          ],
        ],
      ),
    );
  }
}

class _TeamPartRow extends StatelessWidget {
  const _TeamPartRow({
    required this.controller,
    required this.part,
  });

  final AppController controller;
  final TeamPart part;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    final strings = controller.strings;
    final bot = controller.botBySlug(part.botSlug);
    final name = bot?.displayName(strings.lang) ?? part.botSlug;
    final isOk = part.state == 'done';
    final isErr = part.state == 'failed';
    final badgeColor = isOk
        ? palette.ok
        : (isErr ? palette.err : palette.accent);

    return Row(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        BotAvatar(bot: bot, label: name, size: 26),
        const SizedBox(width: 8),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Text(
                    name,
                    style: TextStyle(
                      fontSize: 12.5,
                      fontWeight: FontWeight.w700,
                      color: palette.text,
                    ),
                  ),
                  const SizedBox(width: 6),
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 5,
                      vertical: 1,
                    ),
                    decoration: BoxDecoration(
                      color: badgeColor.withValues(alpha: 0.12),
                      borderRadius: BorderRadius.circular(5),
                    ),
                    child: Text(
                      strings.taskStateLabel(part.state),
                      style: TextStyle(
                        fontSize: 10,
                        fontWeight: FontWeight.w600,
                        color: badgeColor,
                      ),
                    ),
                  ),
                ],
              ),
              if (part.summary.isNotEmpty) ...[
                const SizedBox(height: 2),
                Text(
                  part.summary,
                  style: TextStyle(
                    fontSize: 12,
                    height: 1.35,
                    color: palette.textSecondary,
                  ),
                ),
              ],
              if (part.output.isNotEmpty) ...[
                const SizedBox(height: 3),
                Text(
                  part.output,
                  maxLines: 3,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontSize: 11.5,
                    height: 1.35,
                    color: palette.textMuted,
                  ),
                ),
              ],
            ],
          ),
        ),
      ],
    );
  }
}

class _InfoPill extends StatelessWidget {
  const _InfoPill({
    required this.icon,
    required this.label,
    this.tint,
  });

  final IconData icon;
  final String label;
  final Color? tint;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    final fg = tint ?? palette.textSecondary;
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
      decoration: BoxDecoration(
        color: tint != null ? fg.withValues(alpha: 0.1) : palette.surface2,
        borderRadius: BorderRadius.circular(999),
        border: Border.all(
          color: tint != null ? fg.withValues(alpha: 0.3) : palette.border,
        ),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, size: 13.5, color: fg),
          const SizedBox(width: 5),
          Text(
            label,
            style: TextStyle(
              fontSize: 12,
              fontWeight: FontWeight.w600,
              color: fg,
            ),
          ),
        ],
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
    final palette = context.palette;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 4),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          SizedBox(
            width: 84,
            child: Text(
              label,
              style: TextStyle(
                fontSize: 12.5,
                color: palette.textMuted,
              ),
            ),
          ),
          Expanded(
            child: SelectableText(
              value,
              style: TextStyle(
                fontSize: 12.5,
                fontWeight: FontWeight.w500,
                color: palette.text,
              ),
            ),
          ),
        ],
      ),
    );
  }
}
