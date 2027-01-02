import 'package:flutter/material.dart';

import '../l10n/strings.dart';
import '../models/models.dart';
import '../state/app_controller.dart';
import '../theme/jeobts_theme.dart';
import '../widgets/bot_avatar.dart';

/// Activity feed featuring HITL confirmations ("Waits for you"), search,
/// state filters, task cards, and tap-to-open task details.
class ActivityScreen extends StatefulWidget {
  const ActivityScreen({super.key, required this.controller});

  final AppController controller;

  @override
  State<ActivityScreen> createState() => _ActivityScreenState();
}

class _ActivityScreenState extends State<ActivityScreen> {
  final TextEditingController _searchCtrl = TextEditingController();
  String _query = '';
  String _filter = 'all';

  @override
  void dispose() {
    _searchCtrl.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.controller,
      builder: (context, _) {
        final c = widget.controller;
        final s = c.strings;
        final p = context.palette;
        final compact = c.compactDensity;
        final pad = compact ? 12.0 : 16.0;
        final gap = compact ? 10.0 : 14.0;

        final allTasks = c.tasks;
        final waitingTasks = allTasks.where((t) => t.isWaiting).toList();
        final filtered = _filterTasks(allTasks, c);

        final showWaitingSection = waitingTasks.isNotEmpty &&
            (_filter == 'all' || _query.isNotEmpty);
        final visibleWaiting = showWaitingSection
            ? waitingTasks
                .where((t) => _matchesQuery(t, _query, c))
                .toList(growable: false)
            : const <TaskItem>[];

        final nonWaitingFiltered = showWaitingSection
            ? filtered.where((t) => !t.isWaiting).toList(growable: false)
            : filtered;

        return SafeArea(
          bottom: false,
          child: Align(
            alignment: Alignment.topCenter,
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 920),
              child: CustomScrollView(
                slivers: [
                  SliverPadding(
                    padding: EdgeInsets.fromLTRB(pad, pad, pad, 0),
                    sliver: SliverToBoxAdapter(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          _buildHeader(c, s, p, compact, waitingTasks.length),
                          SizedBox(height: gap),
                          if (visibleWaiting.isNotEmpty) ...[
                            _buildWaitingSection(
                              visibleWaiting,
                              c,
                              s,
                              p,
                              compact,
                            ),
                            SizedBox(height: gap),
                          ],
                          _buildSearchAndFilters(allTasks, s, p, compact),
                          SizedBox(height: compact ? 8 : 12),
                        ],
                      ),
                    ),
                  ),
                  if (nonWaitingFiltered.isEmpty &&
                      (visibleWaiting.isEmpty ||
                          _filter != 'all' ||
                          _query.isNotEmpty))
                    SliverFillRemaining(
                      hasScrollBody: false,
                      child: Center(
                        child: Padding(
                          padding: EdgeInsets.all(pad * 2),
                          child: Column(
                            mainAxisSize: MainAxisSize.min,
                            children: [
                              Icon(
                                Icons.inbox_outlined,
                                size: 36,
                                color: p.textMuted,
                              ),
                              const SizedBox(height: 10),
                              Text(
                                s.noTasks,
                                style: TextStyle(
                                  fontSize: 14,
                                  color: p.textMuted,
                                ),
                                textAlign: TextAlign.center,
                              ),
                            ],
                          ),
                        ),
                      ),
                    )
                  else
                    SliverPadding(
                      padding: EdgeInsets.fromLTRB(pad, 0, pad, pad + 24),
                      sliver: SliverList.separated(
                        itemCount: nonWaitingFiltered.length,
                        separatorBuilder: (_, __) =>
                            SizedBox(height: compact ? 8 : 10),
                        itemBuilder: (context, index) {
                          final task = nonWaitingFiltered[index];
                          return _TaskCard(
                            task: task,
                            bot: c.botBySlug(task.botSlug),
                            lang: c.lang,
                            strings: s,
                            compact: compact,
                            onTap: () => _openTaskDetails(context, task),
                            onCancel: (task.isRunning || task.isQueued)
                                ? () => c.cancelTask(task.id)
                                : null,
                          );
                        },
                      ),
                    ),
                ],
              ),
            ),
          ),
        );
      },
    );
  }

  Widget _buildHeader(
    AppController c,
    AppStrings s,
    JeoPalette p,
    bool compact,
    int waitingCount,
  ) {
    return Row(
      children: [
        Expanded(
          child: Row(
            children: [
              Text(
                s.navActivity,
                style: TextStyle(
                  fontSize: compact ? 20 : 22,
                  fontWeight: FontWeight.w800,
                  letterSpacing: -0.4,
                  color: p.text,
                ),
              ),
              if (waitingCount > 0) ...[
                const SizedBox(width: 8),
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 8,
                    vertical: 2,
                  ),
                  decoration: BoxDecoration(
                    color: p.confirmSoft,
                    borderRadius: BorderRadius.circular(999),
                    border: Border.all(color: p.confirmBorder),
                  ),
                  child: Text(
                    '$waitingCount',
                    style: TextStyle(
                      fontSize: 12,
                      fontWeight: FontWeight.w700,
                      color: p.confirm,
                    ),
                  ),
                ),
              ],
            ],
          ),
        ),
        IconButton(
          tooltip: s.retry,
          onPressed: c.isBusy ? null : c.refreshAll,
          icon: Icon(
            Icons.refresh_rounded,
            color: c.isBusy ? p.textMuted : p.textSecondary,
            size: 20,
          ),
        ),
      ],
    );
  }

  Widget _buildWaitingSection(
    List<TaskItem> waiting,
    AppController c,
    AppStrings s,
    JeoPalette p,
    bool compact,
  ) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            Icon(Icons.pending_actions_rounded, size: 17, color: p.confirm),
            const SizedBox(width: 6),
            Flexible(
              child: Text(
                s.waitsForYou,
                style: TextStyle(
                  fontSize: 13.5,
                  fontWeight: FontWeight.w700,
                  color: p.confirm,
                ),
                overflow: TextOverflow.ellipsis,
              ),
            ),
            const SizedBox(width: 8),
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 1),
              decoration: BoxDecoration(
                color: p.confirm,
                borderRadius: BorderRadius.circular(999),
              ),
              child: Text(
                '${waiting.length}',
                style: TextStyle(
                  fontSize: 11,
                  fontWeight: FontWeight.w700,
                  color: p.confirmInk,
                ),
              ),
            ),
          ],
        ),
        SizedBox(height: compact ? 8 : 10),
        for (var i = 0; i < waiting.length; i++) ...[
          _WaitingConfirmCard(
            task: waiting[i],
            bot: c.botBySlug(
              waiting[i].confirmCard?.botSlug.isNotEmpty == true
                  ? waiting[i].confirmCard!.botSlug
                  : waiting[i].botSlug,
            ),
            lang: c.lang,
            strings: s,
            compact: compact,
            isSubmitting: c.pendingConfirmIds.contains(waiting[i].id),
            onChoice: (choiceIndex) =>
                c.confirmTask(waiting[i].id, choiceIndex),
            onTapDetails: () => _openTaskDetails(context, waiting[i]),
          ),
          if (i < waiting.length - 1) SizedBox(height: compact ? 8 : 10),
        ],
      ],
    );
  }

  Widget _buildSearchAndFilters(
    List<TaskItem> allTasks,
    AppStrings s,
    JeoPalette p,
    bool compact,
  ) {
    final counts = <String, int>{
      'all': allTasks.length,
      'running': allTasks.where((t) => t.isRunning).length,
      'queued': allTasks.where((t) => t.isQueued).length,
      'done': allTasks.where((t) => t.state == 'done').length,
      'failed': allTasks.where((t) => t.state == 'failed').length,
      'cancelled': allTasks.where((t) => t.state == 'cancelled').length,
      'team': allTasks.where((t) => t.isTeamRun).length,
    };

    final filters = <(String, String)>[
      ('all', s.filterAll),
      ('running', s.filterWorking),
      ('queued', s.filterQueued),
      ('done', s.filterDone),
      ('failed', s.filterFailed),
      ('cancelled', s.filterCancelled),
      ('team', s.filterTeamWork),
    ];

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        TextField(
          controller: _searchCtrl,
          onChanged: (value) => setState(() => _query = value.trim()),
          textInputAction: TextInputAction.search,
          decoration: InputDecoration(
            hintText: s.searchTasks,
            prefixIcon: Icon(Icons.search_rounded, size: 19, color: p.textMuted),
            suffixIcon: _query.isEmpty
                ? null
                : IconButton(
                    icon: const Icon(Icons.close_rounded, size: 18),
                    onPressed: () {
                      _searchCtrl.clear();
                      setState(() => _query = '');
                    },
                  ),
          ),
        ),
        SizedBox(height: compact ? 8 : 10),
        SingleChildScrollView(
          scrollDirection: Axis.horizontal,
          child: Row(
            children: [
              for (var i = 0; i < filters.length; i++) ...[
                _buildFilterChip(
                  keyName: filters[i].$1,
                  label: filters[i].$2,
                  count: counts[filters[i].$1] ?? 0,
                  p: p,
                  compact: compact,
                ),
                if (i < filters.length - 1) const SizedBox(width: 6),
              ],
            ],
          ),
        ),
      ],
    );
  }

  Widget _buildFilterChip({
    required String keyName,
    required String label,
    required int count,
    required JeoPalette p,
    required bool compact,
  }) {
    final selected = _filter == keyName;
    final chipLabel = count > 0 ? '$label ($count)' : label;
    return FilterChip(
      selected: selected,
      showCheckmark: false,
      materialTapTargetSize: MaterialTapTargetSize.shrinkWrap,
      visualDensity: compact ? VisualDensity.compact : VisualDensity.standard,
      label: Text(
        chipLabel,
        style: TextStyle(
          fontSize: 12.5,
          fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
          color: selected ? p.accent : p.textSecondary,
        ),
      ),
      backgroundColor: p.surface,
      selectedColor: p.accentSoft,
      side: BorderSide(color: selected ? p.accent : p.border),
      onSelected: (_) => setState(() => _filter = keyName),
    );
  }

  List<TaskItem> _filterTasks(List<TaskItem> tasks, AppController c) {
    return tasks.where((task) {
      if (!_matchesFilter(task, _filter)) return false;
      return _matchesQuery(task, _query, c);
    }).toList(growable: false);
  }

  bool _matchesFilter(TaskItem task, String filter) {
    switch (filter) {
      case 'running':
        return task.isRunning;
      case 'queued':
        return task.isQueued;
      case 'done':
        return task.state == 'done';
      case 'failed':
        return task.state == 'failed';
      case 'cancelled':
        return task.state == 'cancelled';
      case 'team':
        return task.isTeamRun;
      default:
        return true;
    }
  }

  bool _matchesQuery(TaskItem task, String rawQuery, AppController c) {
    if (rawQuery.isEmpty) return true;
    final q = rawQuery.toLowerCase();
    final bot = c.botBySlug(task.botSlug);
    return task.prompt.toLowerCase().contains(q) ||
        task.output.toLowerCase().contains(q) ||
        task.error.toLowerCase().contains(q) ||
        task.botSlug.toLowerCase().contains(q) ||
        (bot?.displayName(c.lang).toLowerCase().contains(q) ?? false) ||
        '#${task.id}'.contains(q);
  }

  void _openTaskDetails(BuildContext context, TaskItem task) {
    final width = MediaQuery.sizeOf(context).width;
    if (width >= 720) {
      showDialog<void>(
        context: context,
        builder: (dialogContext) => Dialog(
          backgroundColor: context.palette.surface,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(16),
            side: BorderSide(color: context.palette.border),
          ),
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 620, maxHeight: 720),
            child: _TaskDetailsContent(
              controller: widget.controller,
              taskId: task.id,
              fallbackTask: task,
              onClose: () => Navigator.of(dialogContext).pop(),
            ),
          ),
        ),
      );
      return;
    }

    showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      backgroundColor: context.palette.surface,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(18)),
      ),
      builder: (sheetContext) => DraggableScrollableSheet(
        expand: false,
        initialChildSize: 0.72,
        minChildSize: 0.45,
        maxChildSize: 0.94,
        builder: (_, scrollCtrl) => _TaskDetailsContent(
          controller: widget.controller,
          taskId: task.id,
          fallbackTask: task,
          scrollController: scrollCtrl,
          onClose: () => Navigator.of(sheetContext).pop(),
        ),
      ),
    );
  }
}

class _WaitingConfirmCard extends StatelessWidget {
  const _WaitingConfirmCard({
    required this.task,
    required this.bot,
    required this.lang,
    required this.strings,
    required this.compact,
    required this.isSubmitting,
    required this.onChoice,
    required this.onTapDetails,
  });

  final TaskItem task;
  final BotInfo? bot;
  final AppLang lang;
  final AppStrings strings;
  final bool compact;
  final bool isSubmitting;
  final ValueChanged<int> onChoice;
  final VoidCallback onTapDetails;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final radius = compact ? 10.0 : 14.0;
    final card = task.confirmCard;
    final botLabel = bot?.displayName(lang) ??
        (task.botSlug.isNotEmpty ? task.botSlug : 'Bot');
    final question =
        (card != null && card.question.isNotEmpty) ? card.question : task.prompt;
    final agent = card?.agent ?? '';
    final model =
        (card != null && card.model.isNotEmpty) ? card.model : task.model;
    final folder = card?.folder ?? '';
    final hasExternal = card?.hasExternalText ?? false;

    return Container(
      decoration: BoxDecoration(
        color: p.confirmSoft,
        borderRadius: BorderRadius.circular(radius),
        border: Border.all(color: p.confirmBorder),
      ),
      child: Padding(
        padding: EdgeInsets.all(compact ? 12 : 14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Row(
              children: [
                _MiniAvatar(bot: bot, fallback: botLabel, size: 34),
                const SizedBox(width: 10),
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        botLabel,
                        style: TextStyle(
                          fontSize: 13.5,
                          fontWeight: FontWeight.w700,
                          color: p.text,
                        ),
                        overflow: TextOverflow.ellipsis,
                      ),
                      Text(
                        strings.confirmHeader,
                        style: TextStyle(
                          fontSize: 12,
                          fontWeight: FontWeight.w600,
                          color: p.confirm,
                        ),
                      ),
                    ],
                  ),
                ),
                if (isSubmitting)
                  SizedBox(
                    width: 18,
                    height: 18,
                    child: CircularProgressIndicator(
                      strokeWidth: 2,
                      color: p.confirm,
                    ),
                  )
                else
                  TextButton(
                    onPressed: onTapDetails,
                    style: TextButton.styleFrom(
                      padding: const EdgeInsets.symmetric(
                        horizontal: 8,
                        vertical: 4,
                      ),
                      minimumSize: Size.zero,
                      tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                      foregroundColor: p.textSecondary,
                    ),
                    child: Text(
                      '#${task.id}',
                      style: const TextStyle(fontSize: 12),
                    ),
                  ),
              ],
            ),
            SizedBox(height: compact ? 8 : 10),
            Text(
              question,
              style: TextStyle(
                fontSize: 13.5,
                height: 1.4,
                color: p.text,
              ),
            ),
            if (agent.isNotEmpty || model.isNotEmpty || folder.isNotEmpty) ...[
              SizedBox(height: compact ? 8 : 10),
              Wrap(
                spacing: 6,
                runSpacing: 6,
                children: [
                  if (agent.isNotEmpty)
                    _MetaPill(
                      icon: Icons.smart_toy_outlined,
                      label: '${strings.confirmAgent}: $agent',
                      color: p.textSecondary,
                      bg: p.surface.withValues(alpha: 0.78),
                      border: p.border,
                    ),
                  if (model.isNotEmpty)
                    _MetaPill(
                      icon: Icons.memory_rounded,
                      label: '${strings.confirmModel}: $model',
                      color: p.textSecondary,
                      bg: p.surface.withValues(alpha: 0.78),
                      border: p.border,
                    ),
                  if (folder.isNotEmpty)
                    _MetaPill(
                      icon: Icons.folder_outlined,
                      label: '${strings.confirmFolder}: $folder',
                      color: p.textSecondary,
                      bg: p.surface.withValues(alpha: 0.78),
                      border: p.border,
                    ),
                ],
              ),
            ],
            if (hasExternal) ...[
              SizedBox(height: compact ? 8 : 10),
              Container(
                padding: const EdgeInsets.symmetric(
                  horizontal: 10,
                  vertical: 8,
                ),
                decoration: BoxDecoration(
                  color: p.warnSoft,
                  borderRadius: BorderRadius.circular(8),
                  border: Border.all(color: p.warn.withValues(alpha: 0.35)),
                ),
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Icon(Icons.warning_amber_rounded, size: 16, color: p.warn),
                    const SizedBox(width: 6),
                    Expanded(
                      child: Text(
                        strings.confirmExternalWarning,
                        style: TextStyle(
                          fontSize: 12,
                          height: 1.35,
                          color: p.warn,
                          fontWeight: FontWeight.w500,
                        ),
                      ),
                    ),
                  ],
                ),
              ),
            ],
            SizedBox(height: compact ? 10 : 12),
            LayoutBuilder(
              builder: (context, constraints) {
                final narrow = constraints.maxWidth < 520;
                final goBtn = FilledButton(
                  key: Key('confirm_go_${task.id}'),
                  onPressed: isSubmitting ? null : () => onChoice(0),
                  style: FilledButton.styleFrom(
                    backgroundColor: p.confirm,
                    foregroundColor: p.confirmInk,
                    minimumSize: Size(0, compact ? 36 : 40),
                    padding: const EdgeInsets.symmetric(
                      horizontal: 14,
                      vertical: 8,
                    ),
                  ),
                  child: Text(
                    strings.confirmOptionGo,
                    textAlign: TextAlign.center,
                  ),
                );
                final dryRunBtn = OutlinedButton(
                  key: Key('confirm_dryrun_${task.id}'),
                  onPressed: isSubmitting ? null : () => onChoice(1),
                  style: OutlinedButton.styleFrom(
                    backgroundColor: p.surface.withValues(alpha: 0.85),
                    foregroundColor: p.text,
                    side: BorderSide(color: p.borderStrong),
                    minimumSize: Size(0, compact ? 36 : 40),
                    padding: const EdgeInsets.symmetric(
                      horizontal: 14,
                      vertical: 8,
                    ),
                  ),
                  child: Text(
                    strings.confirmOptionDryRun,
                    textAlign: TextAlign.center,
                  ),
                );
                final cancelBtn = OutlinedButton(
                  key: Key('confirm_cancel_${task.id}'),
                  onPressed: isSubmitting ? null : () => onChoice(2),
                  style: OutlinedButton.styleFrom(
                    backgroundColor: p.surface.withValues(alpha: 0.7),
                    foregroundColor: p.err,
                    side: BorderSide(color: p.err.withValues(alpha: 0.4)),
                    minimumSize: Size(0, compact ? 36 : 40),
                    padding: const EdgeInsets.symmetric(
                      horizontal: 14,
                      vertical: 8,
                    ),
                  ),
                  child: Text(
                    strings.confirmOptionCancel,
                    textAlign: TextAlign.center,
                  ),
                );

                if (narrow) {
                  return Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      goBtn,
                      const SizedBox(height: 6),
                      dryRunBtn,
                      const SizedBox(height: 6),
                      cancelBtn,
                    ],
                  );
                }
                return Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [goBtn, dryRunBtn, cancelBtn],
                );
              },
            ),
          ],
        ),
      ),
    );
  }
}

class _TaskCard extends StatelessWidget {
  const _TaskCard({
    required this.task,
    required this.bot,
    required this.lang,
    required this.strings,
    required this.compact,
    required this.onTap,
    this.onCancel,
  });

  final TaskItem task;
  final BotInfo? bot;
  final AppLang lang;
  final AppStrings strings;
  final bool compact;
  final VoidCallback onTap;
  final VoidCallback? onCancel;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final radius = compact ? 10.0 : 12.0;
    final botLabel = bot?.displayName(lang) ??
        (task.botSlug.isNotEmpty ? task.botSlug : 'Bot');
    final preview = task.error.isNotEmpty
        ? task.error
        : (task.output.isNotEmpty ? task.output : '');

    return Material(
      color: p.surface,
      borderRadius: BorderRadius.circular(radius),
      child: InkWell(
        onTap: onTap,
        borderRadius: BorderRadius.circular(radius),
        child: Container(
          padding: EdgeInsets.all(compact ? 11 : 14),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(radius),
            border: Border.all(color: p.border),
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  _MiniAvatar(bot: bot, fallback: botLabel, size: 32),
                  const SizedBox(width: 9),
                  Expanded(
                    child: Row(
                      children: [
                        Flexible(
                          child: Text(
                            botLabel,
                            style: TextStyle(
                              fontSize: 13.5,
                              fontWeight: FontWeight.w700,
                              color: p.text,
                            ),
                            overflow: TextOverflow.ellipsis,
                          ),
                        ),
                        if (task.isTeamRun) ...[
                          const SizedBox(width: 6),
                          _MetaPill(
                            icon: Icons.groups_2_outlined,
                            label:
                                '${strings.filterTeamWork} ${task.teamParts.length}',
                            color: p.accent,
                            bg: p.accentSoft,
                            border: p.accent.withValues(alpha: 0.25),
                          ),
                        ],
                      ],
                    ),
                  ),
                  const SizedBox(width: 6),
                  _StateBadge(state: task.state, strings: strings),
                ],
              ),
              SizedBox(height: compact ? 7 : 9),
              Text(
                task.prompt,
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  fontSize: 13.5,
                  height: 1.38,
                  color: p.text,
                ),
              ),
              if (preview.isNotEmpty) ...[
                const SizedBox(height: 4),
                Text(
                  preview,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    fontSize: 12.5,
                    color: task.error.isNotEmpty ? p.err : p.textMuted,
                  ),
                ),
              ],
              SizedBox(height: compact ? 7 : 9),
              Row(
                children: [
                  Expanded(
                    child: Wrap(
                      spacing: 6,
                      runSpacing: 4,
                      crossAxisAlignment: WrapCrossAlignment.center,
                      children: [
                        if (task.createdAt.isNotEmpty)
                          Text(
                            _formatTimestamp(task.createdAt),
                            style: TextStyle(fontSize: 11.5, color: p.textMuted),
                          ),
                        if (task.model.isNotEmpty)
                          Text(
                            '· ${task.model}',
                            style: TextStyle(fontSize: 11.5, color: p.textMuted),
                            overflow: TextOverflow.ellipsis,
                          ),
                        if (task.durationMs > 0)
                          Text(
                            '· ${_formatDuration(task.durationMs)}',
                            style: TextStyle(fontSize: 11.5, color: p.textMuted),
                          ),
                        if (task.dryRun)
                          _MetaPill(
                            label: strings.dryRunBadge,
                            color: p.warn,
                            bg: p.warnSoft,
                            border: p.warn.withValues(alpha: 0.35),
                          ),
                      ],
                    ),
                  ),
                  if (onCancel != null) ...[
                    const SizedBox(width: 8),
                    OutlinedButton(
                      onPressed: onCancel,
                      style: OutlinedButton.styleFrom(
                        foregroundColor: p.err,
                        side: BorderSide(color: p.err.withValues(alpha: 0.45)),
                        minimumSize: const Size(0, 30),
                        padding: const EdgeInsets.symmetric(
                          horizontal: 10,
                          vertical: 4,
                        ),
                        tapTargetSize: MaterialTapTargetSize.shrinkWrap,
                      ),
                      child: Text(
                        strings.stop,
                        style: const TextStyle(fontSize: 12),
                      ),
                    ),
                  ],
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _TaskDetailsContent extends StatelessWidget {
  const _TaskDetailsContent({
    required this.controller,
    required this.taskId,
    required this.fallbackTask,
    required this.onClose,
    this.scrollController,
  });

  final AppController controller;
  final int taskId;
  final TaskItem fallbackTask;
  final VoidCallback onClose;
  final ScrollController? scrollController;

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: controller,
      builder: (context, _) {
        final task = controller.tasks.firstWhere(
          (t) => t.id == taskId,
          orElse: () => fallbackTask,
        );
        final bot = controller.botBySlug(task.botSlug);
        final s = controller.strings;
        final p = context.palette;
        final botLabel = bot?.displayName(controller.lang) ??
            (task.botSlug.isNotEmpty ? task.botSlug : 'Bot');

        return Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 14, 10, 12),
              child: Row(
                children: [
                  _MiniAvatar(bot: bot, fallback: botLabel, size: 36),
                  const SizedBox(width: 10),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          '${s.taskDetailsTitle} #${task.id}',
                          style: TextStyle(
                            fontSize: 15,
                            fontWeight: FontWeight.w700,
                            color: p.text,
                          ),
                        ),
                        Text(
                          botLabel,
                          style: TextStyle(fontSize: 12.5, color: p.textMuted),
                        ),
                      ],
                    ),
                  ),
                  _StateBadge(state: task.state, strings: s),
                  IconButton(
                    onPressed: onClose,
                    icon: Icon(Icons.close_rounded, color: p.textMuted),
                  ),
                ],
              ),
            ),
            Divider(color: p.border, height: 1),
            Flexible(
              child: SingleChildScrollView(
                controller: scrollController,
                padding: const EdgeInsets.all(16),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    _SectionLabel(s.taskPromptLabel),
                    const SizedBox(height: 6),
                    _DetailBox(
                      bg: p.surface2,
                      border: p.border,
                      child: SelectableText(
                        task.prompt,
                        style: TextStyle(fontSize: 13.5, height: 1.45, color: p.text),
                      ),
                    ),
                    if (task.output.isNotEmpty) ...[
                      const SizedBox(height: 14),
                      _SectionLabel(s.taskOutputLabel),
                      const SizedBox(height: 6),
                      _DetailBox(
                        bg: p.surface2,
                        border: p.border,
                        child: SelectableText(
                          task.output,
                          style: TextStyle(
                            fontSize: 13.5,
                            height: 1.45,
                            color: p.text,
                          ),
                        ),
                      ),
                    ],
                    if (task.error.isNotEmpty) ...[
                      const SizedBox(height: 14),
                      _SectionLabel(s.taskErrorLabel, color: p.err),
                      const SizedBox(height: 6),
                      _DetailBox(
                        bg: p.errSoft,
                        border: p.err.withValues(alpha: 0.35),
                        child: SelectableText(
                          task.error,
                          style: TextStyle(
                            fontSize: 13,
                            height: 1.4,
                            color: p.err,
                          ),
                        ),
                      ),
                    ],
                    const SizedBox(height: 14),
                    _SectionLabel(s.taskMetaLabel),
                    const SizedBox(height: 6),
                    Wrap(
                      spacing: 8,
                      runSpacing: 8,
                      children: [
                        if (task.model.isNotEmpty)
                          _MetaPill(
                            label: '${s.modelLabel}: ${task.model}',
                            color: p.textSecondary,
                            bg: p.surface2,
                            border: p.border,
                          ),
                        if (task.thinking.isNotEmpty)
                          _MetaPill(
                            label:
                                '${s.thinkingLabel}: ${s.thinkingLevelLabel(task.thinking)}',
                            color: p.textSecondary,
                            bg: p.surface2,
                            border: p.border,
                          ),
                        if (task.durationMs > 0)
                          _MetaPill(
                            label:
                                '${s.durationLabel}: ${_formatDuration(task.durationMs)}',
                            color: p.textSecondary,
                            bg: p.surface2,
                            border: p.border,
                          ),
                        if (task.createdAt.isNotEmpty)
                          _MetaPill(
                            label: _formatTimestamp(task.createdAt),
                            color: p.textSecondary,
                            bg: p.surface2,
                            border: p.border,
                          ),
                        if (task.dryRun)
                          _MetaPill(
                            label: s.dryRunBadge,
                            color: p.warn,
                            bg: p.warnSoft,
                            border: p.warn.withValues(alpha: 0.35),
                          ),
                      ],
                    ),
                    if (task.isTeamRun) ...[
                      const SizedBox(height: 16),
                      _SectionLabel(s.taskTeamParts),
                      const SizedBox(height: 8),
                      for (var i = 0; i < task.teamParts.length; i++) ...[
                        _TeamPartTile(
                          part: task.teamParts[i],
                          bot: controller.botBySlug(task.teamParts[i].botSlug),
                          lang: controller.lang,
                          strings: s,
                        ),
                        if (i < task.teamParts.length - 1)
                          const SizedBox(height: 8),
                      ],
                    ],
                  ],
                ),
              ),
            ),
            Divider(color: p.border, height: 1),
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 10, 16, 14),
              child: Row(
                mainAxisAlignment: MainAxisAlignment.end,
                children: [
                  if (task.isRunning || task.isQueued) ...[
                    OutlinedButton(
                      onPressed: () => controller.cancelTask(task.id),
                      style: OutlinedButton.styleFrom(
                        foregroundColor: p.err,
                        side: BorderSide(color: p.err.withValues(alpha: 0.45)),
                      ),
                      child: Text(s.stop),
                    ),
                    const SizedBox(width: 8),
                  ],
                  FilledButton(
                    onPressed: onClose,
                    child: Text(s.closeLabel()),
                  ),
                ],
              ),
            ),
          ],
        );
      },
    );
  }
}

class _TeamPartTile extends StatelessWidget {
  const _TeamPartTile({
    required this.part,
    required this.bot,
    required this.lang,
    required this.strings,
  });

  final TeamPart part;
  final BotInfo? bot;
  final AppLang lang;
  final AppStrings strings;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final label = bot?.displayName(lang) ?? part.botSlug;
    return Container(
      padding: const EdgeInsets.all(10),
      decoration: BoxDecoration(
        color: p.surface2,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: p.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              _MiniAvatar(bot: bot, fallback: label, size: 26),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  label,
                  style: TextStyle(
                    fontSize: 13,
                    fontWeight: FontWeight.w700,
                    color: p.text,
                  ),
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              _StateBadge(state: part.state, strings: strings),
            ],
          ),
          if (part.summary.isNotEmpty) ...[
            const SizedBox(height: 6),
            Text(
              part.summary,
              style: TextStyle(fontSize: 12.5, color: p.textSecondary),
            ),
          ],
          if (part.output.isNotEmpty) ...[
            const SizedBox(height: 4),
            Text(
              part.output,
              style: TextStyle(fontSize: 12, color: p.textMuted),
            ),
          ],
        ],
      ),
    );
  }
}

class _StateBadge extends StatelessWidget {
  const _StateBadge({required this.state, required this.strings});

  final String state;
  final AppStrings strings;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final (Color fg, Color bg) = switch (state) {
      'needs_confirm' => (p.confirm, p.confirmSoft),
      'running' => (p.accent, p.accentSoft),
      'queued' => (p.warn, p.warnSoft),
      'done' => (p.ok, p.okSoft),
      'failed' => (p.err, p.errSoft),
      'cancelled' => (p.textMuted, p.surface2),
      _ => (p.textSecondary, p.surface2),
    };
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
      decoration: BoxDecoration(
        color: bg,
        borderRadius: BorderRadius.circular(999),
        border: Border.all(color: fg.withValues(alpha: 0.25)),
      ),
      child: Text(
        strings.taskStateLabel(state),
        style: TextStyle(
          fontSize: 11,
          fontWeight: FontWeight.w700,
          color: fg,
        ),
      ),
    );
  }
}

class _MetaPill extends StatelessWidget {
  const _MetaPill({
    this.icon,
    required this.label,
    required this.color,
    required this.bg,
    required this.border,
  });

  final IconData? icon;
  final String label;
  final Color color;
  final Color bg;
  final Color border;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
      decoration: BoxDecoration(
        color: bg,
        borderRadius: BorderRadius.circular(999),
        border: Border.all(color: border),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (icon != null) ...[
            Icon(icon, size: 12.5, color: color),
            const SizedBox(width: 4),
          ],
          Flexible(
            child: Text(
              label,
              style: TextStyle(
                fontSize: 11.5,
                fontWeight: FontWeight.w500,
                color: color,
              ),
              overflow: TextOverflow.ellipsis,
            ),
          ),
        ],
      ),
    );
  }
}

class _SectionLabel extends StatelessWidget {
  const _SectionLabel(this.text, {this.color});

  final String text;
  final Color? color;

  @override
  Widget build(BuildContext context) {
    return Text(
      text,
      style: TextStyle(
        fontSize: 12,
        fontWeight: FontWeight.w700,
        color: color ?? context.palette.textMuted,
      ),
    );
  }
}

class _DetailBox extends StatelessWidget {
  const _DetailBox({
    required this.bg,
    required this.border,
    required this.child,
  });

  final Color bg;
  final Color border;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: bg,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: border),
      ),
      child: child,
    );
  }
}

class _MiniAvatar extends StatelessWidget {
  const _MiniAvatar({
    required this.bot,
    required this.fallback,
    required this.size,
  });

  final BotInfo? bot;
  final String fallback;
  final double size;

  @override
  Widget build(BuildContext context) {
    return BotAvatar(
      bot: bot,
      avatarId: bot?.avatarId,
      label: fallback,
      size: size,
    );
  }
}

String _formatTimestamp(String raw) {
  final parsed = DateTime.tryParse(raw)?.toLocal();
  if (parsed == null) return raw;
  final hh = parsed.hour.toString().padLeft(2, '0');
  final mm = parsed.minute.toString().padLeft(2, '0');
  final mo = parsed.month.toString().padLeft(2, '0');
  final da = parsed.day.toString().padLeft(2, '0');
  return '$mo-$da $hh:$mm';
}

String _formatDuration(int ms) {
  if (ms < 1000) return '${ms}ms';
  final secs = ms / 1000.0;
  if (secs < 60) return '${secs.toStringAsFixed(1)}s';
  final mins = ms ~/ 60000;
  final remSecs = (ms % 60000) ~/ 1000;
  return '${mins}m ${remSecs}s';
}
