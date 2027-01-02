import 'package:flutter/material.dart';

import '../l10n/strings.dart';
import '../models/models.dart';
import '../theme/jeobts_theme.dart';
import 'bot_avatar.dart';

/// Inline HITL confirmation prompt card for `needs_confirm` tasks.
/// Named [ConfirmCardView] to avoid colliding with the [ConfirmCard] model.
class ConfirmCardView extends StatelessWidget {
  const ConfirmCardView({
    super.key,
    required this.task,
    this.bot,
    required this.strings,
    this.compact = false,
    this.isSubmitting = false,
    required this.onChoose,
  });

  final TaskItem task;
  final BotInfo? bot;
  final AppStrings strings;
  final bool compact;
  final bool isSubmitting;
  final ValueChanged<int> onChoose;

  String _optionLabel(ConfirmCard card, int index, String fallback) {
    if (index >= card.options.length) return fallback;
    final raw = card.options[index].trim();
    if (raw.isEmpty) return fallback;
    final lower = raw.toLowerCase();
    final isDefault = (index == 0 && lower == 'go ahead') ||
        (index == 1 && lower.contains('only test it')) ||
        (index == 2 && lower.contains('cancel this task'));
    if (isDefault) return fallback;
    final prefix = '[${index + 1}] ';
    return raw.startsWith('[') ? raw : '$prefix$raw';
  }

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    final card = task.confirmCard ??
        ConfirmCard(
          kind: 'confirm',
          botSlug: task.botSlug,
          model: task.model,
          question: task.prompt,
        );
    final botName = bot?.displayName(strings.lang) ??
        (card.botSlug.isNotEmpty ? card.botSlug : task.botSlug);
    final radius = compact ? 10.0 : 14.0;
    final pad = compact ? 12.0 : 16.0;

    return Container(
      width: double.infinity,
      padding: EdgeInsets.all(pad),
      decoration: BoxDecoration(
        color: palette.confirmSoft,
        borderRadius: BorderRadius.circular(radius),
        border: Border.all(color: palette.confirmBorder, width: 1.2),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          // Header
          Row(
            children: [
              Container(
                width: compact ? 26 : 30,
                height: compact ? 26 : 30,
                decoration: BoxDecoration(
                  color: palette.confirm.withValues(alpha: 0.14),
                  shape: BoxShape.circle,
                ),
                alignment: Alignment.center,
                child: Icon(
                  Icons.warning_amber_rounded,
                  size: compact ? 16 : 18,
                  color: palette.confirm,
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  strings.confirmHeader,
                  style: TextStyle(
                    fontSize: compact ? 13 : 14,
                    fontWeight: FontWeight.w700,
                    color: palette.confirm,
                    letterSpacing: -0.1,
                  ),
                ),
              ),
              if (isSubmitting)
                SizedBox(
                  width: 16,
                  height: 16,
                  child: CircularProgressIndicator(
                    strokeWidth: 2,
                    color: palette.confirm,
                  ),
                ),
            ],
          ),
          const SizedBox(height: 10),

          // Bot + metadata pills
          Row(
            crossAxisAlignment: CrossAxisAlignment.center,
            children: [
              BotAvatar(
                bot: bot,
                avatarId: bot?.avatarId,
                label: botName,
                size: compact ? 24 : 28,
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  botName,
                  style: TextStyle(
                    fontSize: compact ? 13 : 13.5,
                    fontWeight: FontWeight.w600,
                    color: palette.text,
                  ),
                  overflow: TextOverflow.ellipsis,
                ),
              ),
            ],
          ),
          if (card.agent.isNotEmpty ||
              card.model.isNotEmpty ||
              card.folder.isNotEmpty) ...[
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                if (card.agent.isNotEmpty)
                  _MetaPill(
                    icon: Icons.smart_toy_outlined,
                    label: '${strings.confirmAgent}: ${card.agent}',
                  ),
                if (card.model.isNotEmpty)
                  _MetaPill(
                    icon: Icons.auto_awesome_outlined,
                    label: '${strings.confirmModel}: ${card.model}',
                  ),
                if (card.folder.isNotEmpty)
                  _MetaPill(
                    icon: Icons.folder_outlined,
                    label: '${strings.confirmFolder}: ${card.folder}',
                  ),
              ],
            ),
          ],

          // External text warning
          if (card.hasExternalText) ...[
            const SizedBox(height: 10),
            Container(
              width: double.infinity,
              padding: EdgeInsets.symmetric(
                horizontal: compact ? 9 : 11,
                vertical: compact ? 7 : 9,
              ),
              decoration: BoxDecoration(
                color: palette.warnSoft,
                borderRadius: BorderRadius.circular(8),
                border: Border.all(color: palette.warn.withValues(alpha: 0.45)),
              ),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Icon(
                    Icons.shield_outlined,
                    size: 16,
                    color: palette.warn,
                  ),
                  const SizedBox(width: 7),
                  Expanded(
                    child: Text(
                      strings.confirmExternalWarning,
                      style: TextStyle(
                        fontSize: 12,
                        height: 1.35,
                        fontWeight: FontWeight.w500,
                        color: palette.warn,
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ],

          // Question / prompt
          const SizedBox(height: 10),
          Container(
            width: double.infinity,
            padding: EdgeInsets.all(compact ? 10 : 12),
            decoration: BoxDecoration(
              color: palette.surface.withValues(alpha: 0.85),
              borderRadius: BorderRadius.circular(10),
              border: Border.all(color: palette.border),
            ),
            child: SelectableText(
              card.question.isNotEmpty ? card.question : task.prompt,
              style: TextStyle(
                fontSize: compact ? 13 : 13.5,
                height: 1.45,
                color: palette.text,
              ),
            ),
          ),

          // Actions
          const SizedBox(height: 12),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              FilledButton.icon(
                onPressed: isSubmitting ? null : () => onChoose(0),
                style: FilledButton.styleFrom(
                  backgroundColor: palette.confirm,
                  foregroundColor: palette.confirmInk,
                  disabledBackgroundColor:
                      palette.confirm.withValues(alpha: 0.45),
                  disabledForegroundColor:
                      palette.confirmInk.withValues(alpha: 0.8),
                  padding: EdgeInsets.symmetric(
                    horizontal: compact ? 12 : 14,
                    vertical: compact ? 8 : 10,
                  ),
                ),
                icon: isSubmitting
                    ? SizedBox(
                        width: 14,
                        height: 14,
                        child: CircularProgressIndicator(
                          strokeWidth: 2,
                          color: palette.confirmInk,
                        ),
                      )
                    : const Icon(Icons.check_rounded, size: 16),
                label: Text(
                  _optionLabel(card, 0, strings.confirmOptionGo),
                  style: const TextStyle(
                    fontSize: 12.5,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              OutlinedButton.icon(
                onPressed: isSubmitting ? null : () => onChoose(1),
                style: OutlinedButton.styleFrom(
                  backgroundColor: palette.surface,
                  foregroundColor: palette.text,
                  side: BorderSide(color: palette.borderStrong),
                  padding: EdgeInsets.symmetric(
                    horizontal: compact ? 12 : 14,
                    vertical: compact ? 8 : 10,
                  ),
                ),
                icon: const Icon(Icons.science_outlined, size: 16),
                label: Text(
                  _optionLabel(card, 1, strings.confirmOptionDryRun),
                  style: const TextStyle(
                    fontSize: 12.5,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
              OutlinedButton.icon(
                onPressed: isSubmitting ? null : () => onChoose(2),
                style: OutlinedButton.styleFrom(
                  backgroundColor: palette.surface,
                  foregroundColor: palette.err,
                  side: BorderSide(color: palette.err.withValues(alpha: 0.45)),
                  padding: EdgeInsets.symmetric(
                    horizontal: compact ? 12 : 14,
                    vertical: compact ? 8 : 10,
                  ),
                ),
                icon: const Icon(Icons.close_rounded, size: 16),
                label: Text(
                  _optionLabel(card, 2, strings.confirmOptionCancel),
                  style: const TextStyle(
                    fontSize: 12.5,
                    fontWeight: FontWeight.w600,
                  ),
                ),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _MetaPill extends StatelessWidget {
  const _MetaPill({required this.icon, required this.label});

  final IconData icon;
  final String label;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    return Container(
      constraints: const BoxConstraints(maxWidth: 320),
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
      decoration: BoxDecoration(
        color: palette.surface.withValues(alpha: 0.9),
        borderRadius: BorderRadius.circular(999),
        border: Border.all(color: palette.border),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, size: 12.5, color: palette.textMuted),
          const SizedBox(width: 4),
          Flexible(
            child: Text(
              label,
              style: TextStyle(
                fontSize: 11.5,
                color: palette.textSecondary,
                fontWeight: FontWeight.w500,
              ),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          ),
        ],
      ),
    );
  }
}
