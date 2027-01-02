import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../models/models.dart';
import '../state/app_controller.dart';
import '../theme/jeobts_theme.dart';

/// Message composer bar with `+` options modal sheet, active option chips,
/// group `@mention` quick-inserts, and platform-correct Enter handling.
class ComposerBar extends StatefulWidget {
  const ComposerBar({
    super.key,
    required this.controller,
  });

  final AppController controller;

  @override
  State<ComposerBar> createState() => _ComposerBarState();
}

class _ComposerBarState extends State<ComposerBar> {
  final TextEditingController _textController = TextEditingController();
  late final FocusNode _focusNode;

  bool get _isDesktopPlatform {
    switch (defaultTargetPlatform) {
      case TargetPlatform.macOS:
      case TargetPlatform.windows:
      case TargetPlatform.linux:
        return true;
      case TargetPlatform.android:
      case TargetPlatform.iOS:
      case TargetPlatform.fuchsia:
        return false;
    }
  }

  @override
  void initState() {
    super.initState();
    _focusNode = FocusNode(onKeyEvent: _handleKeyEvent);
  }

  @override
  void dispose() {
    _focusNode.dispose();
    _textController.dispose();
    super.dispose();
  }

  KeyEventResult _handleKeyEvent(FocusNode node, KeyEvent event) {
    if (!_isDesktopPlatform) return KeyEventResult.ignored;
    if (event is! KeyDownEvent) return KeyEventResult.ignored;
    final isEnter = event.logicalKey == LogicalKeyboardKey.enter ||
        event.logicalKey == LogicalKeyboardKey.numpadEnter;
    if (!isEnter) return KeyEventResult.ignored;
    if (HardwareKeyboard.instance.isShiftPressed) {
      return KeyEventResult.ignored;
    }
    // Never submit while an IME (e.g., Korean Hangul) is composing text.
    final composing = _textController.value.composing;
    if (composing.isValid && !composing.isCollapsed) {
      return KeyEventResult.ignored;
    }
    _submit();
    return KeyEventResult.handled;
  }

  void _submit() {
    final text = _textController.text.trim();
    if (text.isEmpty || widget.controller.isBusy) return;
    _textController.clear();
    setState(() {});
    widget.controller.sendMessage(text);
    _focusNode.requestFocus();
  }

  void _insertMention(String slug) {
    final value = _textController.value;
    final insertion = '@$slug ';
    final sel = value.selection;
    final start = sel.isValid ? sel.start : value.text.length;
    final end = sel.isValid ? sel.end : value.text.length;
    final prefix = value.text.substring(0, start);
    final needsSpace =
        prefix.isNotEmpty && !prefix.endsWith(' ') && !prefix.endsWith('\n');
    final patch = needsSpace ? ' $insertion' : insertion;
    final nextText = value.text.replaceRange(start, end, patch);
    final nextOffset = start + patch.length;
    _textController.value = TextEditingValue(
      text: nextText,
      selection: TextSelection.collapsed(offset: nextOffset),
    );
    setState(() {});
    _focusNode.requestFocus();
  }

  String _shortFolderName(String path) {
    final trimmed = path.trim().replaceAll(RegExp(r'[/\\]+$'), '');
    if (trimmed.isEmpty) return '';
    final segments = trimmed.split(RegExp(r'[/\\]'));
    return segments.isNotEmpty ? segments.last : trimmed;
  }

  Future<void> _openOptionsSheet() async {
    await showModalBottomSheet<void>(
      context: context,
      isScrollControlled: true,
      useSafeArea: true,
      backgroundColor: context.palette.surface,
      shape: const RoundedRectangleBorder(
        borderRadius: BorderRadius.vertical(top: Radius.circular(18)),
      ),
      builder: (_) => _ComposerOptionsSheet(controller: widget.controller),
    );
  }

  @override
  Widget build(BuildContext context) {
    final c = widget.controller;
    final strings = c.strings;
    final palette = context.palette;
    final compact = c.compactDensity;
    final target = c.activeTarget;
    final room = target?.kind == ChatTargetKind.room
        ? c.roomById(target!.id)
        : null;
    final canSend = _textController.text.trim().isNotEmpty && !c.isBusy;

    final chips = <Widget>[];
    if (c.composerThinking.isNotEmpty && c.composerThinking != 'medium') {
      chips.add(
        _OptionChip(
          icon: Icons.psychology_outlined,
          label: strings.thinkingLevelLabel(c.composerThinking),
          onRemove: () => c.setComposerOptions(thinking: 'medium'),
        ),
      );
    }
    if (c.composerModel.isNotEmpty && c.composerModel != 'auto') {
      chips.add(
        _OptionChip(
          icon: Icons.auto_awesome_outlined,
          label: c.composerModel,
          onRemove: () => c.setComposerOptions(model: 'auto'),
        ),
      );
    }
    if (c.composerCodingFiles) {
      final folder = _shortFolderName(c.composerCodingWorkspace);
      chips.add(
        _OptionChip(
          icon: Icons.folder_outlined,
          label: folder.isNotEmpty ? folder : strings.changeFilesTitle,
          accentColor: palette.confirm,
          onRemove: () => c.setComposerOptions(codingFiles: false),
        ),
      );
    }
    if (c.composerRequireConfirm) {
      chips.add(
        _OptionChip(
          icon: Icons.shield_outlined,
          label: strings.requireConfirmTitle,
          accentColor: palette.confirm,
          onRemove: () => c.setComposerOptions(requireConfirm: false),
        ),
      );
    }
    if (c.composerDryRun) {
      chips.add(
        _OptionChip(
          icon: Icons.science_outlined,
          label: strings.dryRunBadge,
          onRemove: () => c.setComposerOptions(dryRun: false),
        ),
      );
    }

    return Container(
      decoration: BoxDecoration(
        color: palette.surface,
        border: Border(top: BorderSide(color: palette.border)),
      ),
      child: SafeArea(
        top: false,
        child: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 792),
            child: Padding(
              padding: EdgeInsets.fromLTRB(
                compact ? 10 : 14,
                compact ? 6 : 8,
                compact ? 10 : 14,
                compact ? 8 : 12,
              ),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  // Group @mention quick-insert strip
                  if (room != null && room.members.isNotEmpty) ...[
                    SizedBox(
                      height: 28,
                      child: ListView.separated(
                        scrollDirection: Axis.horizontal,
                        itemCount: room.members.length,
                        separatorBuilder: (_, __) => const SizedBox(width: 6),
                        itemBuilder: (context, index) {
                          final slug = room.members[index];
                          final bot = c.botBySlug(slug);
                          return ActionChip(
                            visualDensity: VisualDensity.compact,
                            padding: const EdgeInsets.symmetric(horizontal: 6),
                            labelPadding:
                                const EdgeInsets.symmetric(horizontal: 2),
                            avatar: Icon(
                              Icons.alternate_email_rounded,
                              size: 13,
                              color: palette.accent,
                            ),
                            label: Text(
                              bot?.displayName(strings.lang) ?? slug,
                              style: TextStyle(
                                fontSize: 11.5,
                                color: palette.textSecondary,
                                fontWeight: FontWeight.w500,
                              ),
                            ),
                            backgroundColor: palette.surface2,
                            side: BorderSide(color: palette.border),
                            onPressed: () => _insertMention(slug),
                          );
                        },
                      ),
                    ),
                    const SizedBox(height: 6),
                  ],

                  // Active option chips
                  if (chips.isNotEmpty) ...[
                    SingleChildScrollView(
                      scrollDirection: Axis.horizontal,
                      child: Row(
                        children: [
                          for (var i = 0; i < chips.length; i++) ...[
                            if (i > 0) const SizedBox(width: 6),
                            chips[i],
                          ],
                        ],
                      ),
                    ),
                    const SizedBox(height: 8),
                  ],

                  // Rounded input container
                  Container(
                    padding: const EdgeInsets.symmetric(
                      horizontal: 6,
                      vertical: 5,
                    ),
                    decoration: BoxDecoration(
                      color: palette.surface2,
                      borderRadius: BorderRadius.circular(compact ? 12 : 16),
                      border: Border.all(color: palette.borderStrong),
                    ),
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.end,
                      children: [
                        IconButton(
                          tooltip: strings.composerOptions,
                          onPressed: _openOptionsSheet,
                          style: IconButton.styleFrom(
                            backgroundColor: chips.isNotEmpty
                                ? palette.accentSoft
                                : Colors.transparent,
                            foregroundColor: chips.isNotEmpty
                                ? palette.accent
                                : palette.textSecondary,
                            minimumSize: const Size(36, 36),
                            maximumSize: const Size(36, 36),
                            padding: EdgeInsets.zero,
                          ),
                          icon: const Icon(Icons.add_rounded, size: 20),
                        ),
                        const SizedBox(width: 4),
                        Expanded(
                          child: TextField(
                            controller: _textController,
                            focusNode: _focusNode,
                            minLines: 1,
                            maxLines: 5,
                            keyboardType: TextInputType.multiline,
                            textInputAction: TextInputAction.newline,
                            onChanged: (_) => setState(() {}),
                            style: TextStyle(
                              fontSize: compact ? 13.5 : 14,
                              height: 1.4,
                              color: palette.text,
                            ),
                            decoration: InputDecoration(
                              hintText: strings.messageHint,
                              hintStyle: TextStyle(color: palette.textMuted),
                              border: InputBorder.none,
                              enabledBorder: InputBorder.none,
                              focusedBorder: InputBorder.none,
                              filled: false,
                              isDense: true,
                              contentPadding: const EdgeInsets.symmetric(
                                horizontal: 6,
                                vertical: 9,
                              ),
                            ),
                          ),
                        ),
                        const SizedBox(width: 4),
                        IconButton.filled(
                          tooltip: strings.send,
                          onPressed: canSend ? _submit : null,
                          style: IconButton.styleFrom(
                            backgroundColor: palette.accent,
                            foregroundColor: Colors.white,
                            disabledBackgroundColor: palette.border,
                            disabledForegroundColor: palette.textMuted,
                            minimumSize: const Size(36, 36),
                            maximumSize: const Size(36, 36),
                            padding: EdgeInsets.zero,
                          ),
                          icon: const Icon(Icons.arrow_upward_rounded, size: 19),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _OptionChip extends StatelessWidget {
  const _OptionChip({
    required this.icon,
    required this.label,
    required this.onRemove,
    this.accentColor,
  });

  final IconData icon;
  final String label;
  final VoidCallback onRemove;
  final Color? accentColor;

  @override
  Widget build(BuildContext context) {
    final palette = context.palette;
    final fg = accentColor ?? palette.accent;
    return Container(
      padding: const EdgeInsets.fromLTRB(8, 4, 4, 4),
      decoration: BoxDecoration(
        color: fg.withValues(alpha: 0.1),
        borderRadius: BorderRadius.circular(999),
        border: Border.all(color: fg.withValues(alpha: 0.28)),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Icon(icon, size: 13, color: fg),
          const SizedBox(width: 4),
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 160),
            child: Text(
              label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(
                fontSize: 11.5,
                fontWeight: FontWeight.w600,
                color: fg,
              ),
            ),
          ),
          const SizedBox(width: 2),
          InkWell(
            onTap: onRemove,
            borderRadius: BorderRadius.circular(999),
            child: Padding(
              padding: const EdgeInsets.all(2),
              child: Icon(Icons.close_rounded, size: 13, color: fg),
            ),
          ),
        ],
      ),
    );
  }
}

class _ComposerOptionsSheet extends StatefulWidget {
  const _ComposerOptionsSheet({required this.controller});

  final AppController controller;

  @override
  State<_ComposerOptionsSheet> createState() => _ComposerOptionsSheetState();
}

class _ComposerOptionsSheetState extends State<_ComposerOptionsSheet> {
  static const List<String> _thinkingLevels = [
    'off',
    'low',
    'medium',
    'high',
    'max',
  ];

  late String _thinking;
  late String _model;
  late bool _requireConfirm;
  late bool _dryRun;
  late bool _codingFiles;
  late final TextEditingController _folderController;

  @override
  void initState() {
    super.initState();
    final c = widget.controller;
    _thinking = c.composerThinking.isEmpty ? 'medium' : c.composerThinking;
    _model = c.composerModel.isEmpty ? 'auto' : c.composerModel;
    _requireConfirm = c.composerRequireConfirm;
    _dryRun = c.composerDryRun;
    _codingFiles = c.composerCodingFiles;
    _folderController = TextEditingController(text: c.composerCodingWorkspace);
  }

  @override
  void dispose() {
    _folderController.dispose();
    super.dispose();
  }

  List<String> _availableModels() {
    final models = <String>['auto'];
    for (final provider in widget.controller.providers) {
      if (!provider.ready) continue;
      final candidate = provider.defaultModel.trim().isNotEmpty
          ? provider.defaultModel.trim()
          : provider.id.trim();
      if (candidate.isNotEmpty && !models.contains(candidate)) {
        models.add(candidate);
      }
    }
    if (!models.contains(_model) && _model.isNotEmpty) {
      models.add(_model);
    }
    return models;
  }

  @override
  Widget build(BuildContext context) {
    final strings = widget.controller.strings;
    final palette = context.palette;
    final models = _availableModels();
    final bottomInset = MediaQuery.of(context).viewInsets.bottom;

    return Padding(
      padding: EdgeInsets.only(bottom: bottomInset),
      child: SingleChildScrollView(
        padding: const EdgeInsets.fromLTRB(20, 12, 20, 20),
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
            const SizedBox(height: 14),
            Text(
              strings.composerOptions,
              style: TextStyle(
                fontSize: 16,
                fontWeight: FontWeight.w700,
                color: palette.text,
              ),
            ),
            const SizedBox(height: 16),

            // Thinking level chips
            Text(
              strings.thinkingLabel,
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
              children: _thinkingLevels.map((level) {
                final selected = _thinking == level;
                return ChoiceChip(
                  label: Text(strings.thinkingLevelLabel(level)),
                  selected: selected,
                  onSelected: (_) => setState(() => _thinking = level),
                  selectedColor: palette.accentSoft,
                  labelStyle: TextStyle(
                    fontSize: 12.5,
                    fontWeight: selected ? FontWeight.w700 : FontWeight.w500,
                    color: selected ? palette.accent : palette.textSecondary,
                  ),
                  side: BorderSide(
                    color: selected
                        ? palette.accent.withValues(alpha: 0.45)
                        : palette.border,
                  ),
                );
              }).toList(),
            ),
            const SizedBox(height: 18),

            // Model selector
            Text(
              strings.modelLabel,
              style: TextStyle(
                fontSize: 12.5,
                fontWeight: FontWeight.w600,
                color: palette.textSecondary,
              ),
            ),
            const SizedBox(height: 8),
            DropdownButtonFormField<String>(
              value: models.contains(_model) ? _model : 'auto',
              isExpanded: true,
              decoration: InputDecoration(
                contentPadding: const EdgeInsets.symmetric(
                  horizontal: 12,
                  vertical: 10,
                ),
                fillColor: palette.surface2,
              ),
              dropdownColor: palette.surface,
              items: models.map((m) {
                return DropdownMenuItem<String>(
                  value: m,
                  child: Text(
                    m == 'auto' ? strings.modelAuto : m,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(fontSize: 13.5, color: palette.text),
                  ),
                );
              }).toList(),
              onChanged: (value) {
                if (value != null) setState(() => _model = value);
              },
            ),
            const SizedBox(height: 14),
            Divider(color: palette.border),
            const SizedBox(height: 4),

            // Switches
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              value: _codingFiles,
              onChanged: (val) => setState(() {
                _codingFiles = val;
                if (val) _requireConfirm = true;
              }),
              title: Text(
                strings.changeFilesTitle,
                style: TextStyle(
                  fontSize: 13.5,
                  fontWeight: FontWeight.w600,
                  color: palette.text,
                ),
              ),
              subtitle: Text(
                strings.changeFilesSubtitle,
                style: TextStyle(fontSize: 12, color: palette.textMuted),
              ),
            ),
            if (_codingFiles) ...[
              const SizedBox(height: 4),
              TextField(
                controller: _folderController,
                style: TextStyle(fontSize: 13, color: palette.text),
                decoration: InputDecoration(
                  labelText: strings.folderLabel,
                  hintText: strings.folderHint,
                  prefixIcon: Icon(
                    Icons.folder_outlined,
                    size: 18,
                    color: palette.textMuted,
                  ),
                ),
              ),
              const SizedBox(height: 8),
            ],
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              value: _requireConfirm,
              onChanged: (val) => setState(() => _requireConfirm = val),
              title: Text(
                strings.requireConfirmTitle,
                style: TextStyle(
                  fontSize: 13.5,
                  fontWeight: FontWeight.w600,
                  color: palette.text,
                ),
              ),
            ),
            SwitchListTile(
              contentPadding: EdgeInsets.zero,
              value: _dryRun,
              onChanged: (val) => setState(() => _dryRun = val),
              title: Text(
                strings.dryRunTitle,
                style: TextStyle(
                  fontSize: 13.5,
                  fontWeight: FontWeight.w600,
                  color: palette.text,
                ),
              ),
            ),
            const SizedBox(height: 16),

            // Reset & Apply
            Row(
              children: [
                TextButton(
                  onPressed: () {
                    widget.controller.resetComposerOptions();
                    Navigator.of(context).pop();
                  },
                  child: Text(strings.reset),
                ),
                const Spacer(),
                FilledButton(
                  onPressed: () {
                    widget.controller.setComposerOptions(
                      thinking: _thinking,
                      model: _model,
                      requireConfirm: _requireConfirm,
                      dryRun: _dryRun,
                      codingFiles: _codingFiles,
                      codingWorkspace: _folderController.text.trim(),
                    );
                    Navigator.of(context).pop();
                  },
                  child: Text(strings.apply),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}
