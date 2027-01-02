import 'package:flutter/material.dart';

import '../l10n/strings.dart';
import '../models/models.dart';
import '../state/app_controller.dart';
import '../theme/jeobts_theme.dart';
import '../widgets/bot_avatar.dart';

/// Team overview (hero, 8-bot roster, route preview) and Self-Evolving
/// Control Plane monitor (JEV, Skills HITL, kg.db ontology, CUA gate).
class TeamMonitorScreen extends StatefulWidget {
  const TeamMonitorScreen({super.key, required this.controller});

  final AppController controller;

  @override
  State<TeamMonitorScreen> createState() => _TeamMonitorScreenState();
}

class _TeamMonitorScreenState extends State<TeamMonitorScreen> {
  final TextEditingController _routeCtrl = TextEditingController();
  int _tabIndex = 0; // 0 = Team, 1 = Control Plane
  bool _previewLoading = false;
  RoutePreviewResult? _previewResult;
  bool _updatingJev = false;

  @override
  void dispose() {
    _routeCtrl.dispose();
    super.dispose();
  }

  Future<void> _runRoutePreview() async {
    final text = _routeCtrl.text.trim();
    if (text.isEmpty || _previewLoading) return;
    setState(() => _previewLoading = true);
    try {
      final RoutePreviewResult? result =
          await widget.controller.previewRoute(text);
      if (!mounted) return;
      setState(() => _previewResult = result);
    } catch (e) {
      if (!mounted) return;
      widget.controller.showToast('$e', isError: true);
    } finally {
      if (mounted) {
        setState(() => _previewLoading = false);
      }
    }
  }

  Future<void> _changeJevMode(String mode) async {
    if (_updatingJev) return;
    setState(() => _updatingJev = true);
    try {
      await widget.controller.setJevMode(mode);
    } finally {
      if (mounted) {
        setState(() => _updatingJev = false);
      }
    }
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
        final gap = compact ? 12.0 : 16.0;

        return SafeArea(
          bottom: false,
          child: Align(
            alignment: Alignment.topCenter,
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 960),
              child: ListView(
                padding: EdgeInsets.fromLTRB(pad, pad, pad, pad + 24),
                children: [
                  Row(
                    children: [
                      Expanded(
                        child: Text(
                          s.navTeam,
                          style: TextStyle(
                            fontSize: compact ? 20 : 22,
                            fontWeight: FontWeight.w800,
                            letterSpacing: -0.4,
                            color: p.text,
                          ),
                        ),
                      ),
                      IconButton(
                        tooltip: s.retry,
                        onPressed: c.isBusy ? null : c.refreshAll,
                        icon: Icon(
                          Icons.refresh_rounded,
                          size: 20,
                          color: c.isBusy ? p.textMuted : p.textSecondary,
                        ),
                      ),
                    ],
                  ),
                  SizedBox(height: compact ? 8 : 12),
                  _SegmentedTabs(
                    index: _tabIndex,
                    labels: [s.tabTeamOverview, s.tabControlPlane],
                    onChanged: (i) => setState(() => _tabIndex = i),
                    compact: compact,
                  ),
                  SizedBox(height: gap),
                  if (_tabIndex == 0)
                    _buildTeamTab(c, s, p, compact, gap)
                  else
                    _buildControlPlaneTab(c, s, p, compact, gap),
                ],
              ),
            ),
          ),
        );
      },
    );
  }

  Widget _buildTeamTab(
    AppController c,
    AppStrings s,
    JeoPalette p,
    bool compact,
    double gap,
  ) {
    final team = c.team;
    final hostBot = c.botBySlug(team.hostSlug);
    final hostName = hostBot?.displayName(c.lang) ?? team.hostSlug;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _TeamHeroCard(
          enabled: team.enabled,
          hostName: hostName,
          botCount: c.bots.length,
          strings: s,
          compact: compact,
        ),
        SizedBox(height: gap),
        Text(
          '${s.rosterTitle} (${c.bots.length})',
          style: TextStyle(
            fontSize: 14,
            fontWeight: FontWeight.w700,
            color: p.text,
          ),
        ),
        SizedBox(height: compact ? 8 : 10),
        LayoutBuilder(
          builder: (context, constraints) {
            final columns = constraints.maxWidth >= 600 ? 2 : 1;
            final spacing = compact ? 8.0 : 10.0;
            final itemWidth =
                (constraints.maxWidth - spacing * (columns - 1)) / columns;
            return Wrap(
              spacing: spacing,
              runSpacing: spacing,
              children: [
                for (final bot in c.bots)
                  SizedBox(
                    width: itemWidth,
                    child: _BotRosterCard(
                      bot: bot,
                      isHost: bot.isHost || bot.slug == team.hostSlug,
                      lang: c.lang,
                      strings: s,
                      compact: compact,
                    ),
                  ),
              ],
            );
          },
        ),
        SizedBox(height: gap),
        _buildRoutePreviewCard(c, s, p, compact),
      ],
    );
  }

  Widget _buildRoutePreviewCard(
    AppController c,
    AppStrings s,
    JeoPalette p,
    bool compact,
  ) {
    final radius = compact ? 10.0 : 14.0;
    final preview = _previewResult;
    final chosenBot = preview != null ? c.botBySlug(preview.chosenBot) : null;

    return Container(
      padding: EdgeInsets.all(compact ? 12 : 16),
      decoration: BoxDecoration(
        color: p.surface,
        borderRadius: BorderRadius.circular(radius),
        border: Border.all(color: p.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Icon(Icons.alt_route_rounded, size: 18, color: p.accent),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  s.routePreviewTitle,
                  style: TextStyle(
                    fontSize: 14.5,
                    fontWeight: FontWeight.w700,
                    color: p.text,
                  ),
                ),
              ),
            ],
          ),
          const SizedBox(height: 6),
          Text(
            s.routePreviewHint,
            style: TextStyle(fontSize: 12.5, color: p.textMuted),
          ),
          SizedBox(height: compact ? 8 : 12),
          LayoutBuilder(
            builder: (context, constraints) {
              final narrow = constraints.maxWidth < 460;
              final input = TextField(
                controller: _routeCtrl,
                onSubmitted: (_) => _runRoutePreview(),
                decoration: InputDecoration(
                  hintText: s.messageHint,
                ),
              );
              final btn = FilledButton(
                onPressed: _previewLoading ? null : _runRoutePreview,
                child: _previewLoading
                    ? const SizedBox(
                        width: 16,
                        height: 16,
                        child: CircularProgressIndicator(
                          strokeWidth: 2,
                          color: Colors.white,
                        ),
                      )
                    : Text(s.previewBtn),
              );
              if (narrow) {
                return Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    input,
                    const SizedBox(height: 8),
                    btn,
                  ],
                );
              }
              return Row(
                children: [
                  Expanded(child: input),
                  const SizedBox(width: 8),
                  btn,
                ],
              );
            },
          ),
          if (preview != null) ...[
            SizedBox(height: compact ? 10 : 12),
            Container(
              padding: const EdgeInsets.all(12),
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
                      _MiniAvatar(
                        bot: chosenBot,
                        fallback: chosenBot?.displayName(c.lang) ??
                            preview.chosenBot,
                        size: 30,
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          chosenBot?.displayName(c.lang) ?? preview.chosenBot,
                          style: TextStyle(
                            fontSize: 13.5,
                            fontWeight: FontWeight.w700,
                            color: p.text,
                          ),
                          overflow: TextOverflow.ellipsis,
                        ),
                      ),
                      _StatusPill(
                        label: preview.mode.toUpperCase(),
                        fg: p.accent,
                        bg: p.accentSoft,
                      ),
                    ],
                  ),
                  if (preview.reason.isNotEmpty) ...[
                    const SizedBox(height: 8),
                    Text(
                      preview.reason,
                      style: TextStyle(
                        fontSize: 12.5,
                        height: 1.4,
                        color: p.textSecondary,
                      ),
                    ),
                  ],
                  if (preview.subtasks.isNotEmpty) ...[
                    const SizedBox(height: 8),
                    for (final sub in preview.subtasks)
                      Padding(
                        padding: const EdgeInsets.only(top: 4),
                        child: Row(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              '• ',
                              style: TextStyle(
                                fontSize: 12.5,
                                fontWeight: FontWeight.w700,
                                color: p.accent,
                              ),
                            ),
                            Expanded(
                              child: Text(
                                sub,
                                style: TextStyle(
                                  fontSize: 12.5,
                                  color: p.text,
                                ),
                              ),
                            ),
                          ],
                        ),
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

  Widget _buildControlPlaneTab(
    AppController c,
    AppStrings s,
    JeoPalette p,
    bool compact,
    double gap,
  ) {
    final evolve = c.evolve;
    final canEditJev =
        c.connection.isDemo || (c.connection.isLocal && c.connection.isOwner);
    final mbUsed = evolve.kgSizeBytes / (1024 * 1024);
    final mbCap = evolve.kgCapBytes / (1024 * 1024);
    final driftPct = evolve.ontologyDriftRatio * 100;
    final driftColor = driftPct < 10
        ? p.ok
        : (driftPct < 25 ? p.warn : p.err);
    final kgBarColor = evolve.kgUsageFraction > 0.85
        ? p.err
        : (evolve.kgUsageFraction > 0.65 ? p.warn : p.accent);

    final jevModes = <(String, String)>[
      ('off', s.jevOff),
      ('shadow', s.jevWatch),
      ('advisory', s.jevAssist),
      ('enforce', s.jevStrict),
    ];

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        // JEV Decision Mode
        _PanelCard(
          compact: compact,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Icon(Icons.tune_rounded, size: 18, color: p.accent),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      s.jevTitle,
                      style: TextStyle(
                        fontSize: 14.5,
                        fontWeight: FontWeight.w700,
                        color: p.text,
                      ),
                    ),
                  ),
                  _StatusPill(
                    label: s.jevModeLabel(evolve.jevMode),
                    fg: evolve.jevMode == 'off' ? p.textMuted : p.accent,
                    bg: evolve.jevMode == 'off' ? p.surface2 : p.accentSoft,
                  ),
                ],
              ),
              SizedBox(height: compact ? 10 : 12),
              _ModeSelectorBar(
                options: jevModes,
                selectedValue: evolve.jevMode,
                enabled: canEditJev && !_updatingJev,
                onSelected: _changeJevMode,
                compact: compact,
              ),
              if (!canEditJev) ...[
                const SizedBox(height: 8),
                Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Icon(Icons.lock_outline_rounded, size: 15, color: p.textMuted),
                    const SizedBox(width: 6),
                    Expanded(
                      child: Text(
                        s.jevOwnerNote,
                        style: TextStyle(fontSize: 12, color: p.textMuted),
                      ),
                    ),
                  ],
                ),
              ],
              SizedBox(height: compact ? 10 : 12),
              Row(
                children: [
                  Expanded(
                    child: _KpiTile(
                      label: s.jevDecisionsLabel,
                      value: '${evolve.jevDecisions}',
                      compact: compact,
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: _KpiTile(
                      label: s.rtkSavingsLabel,
                      value: '${evolve.rtkSavingsPct.toStringAsFixed(1)}%',
                      valueColor: p.ok,
                      compact: compact,
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
        SizedBox(height: gap),

        // Skills HITL
        _PanelCard(
          compact: compact,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Icon(Icons.extension_outlined, size: 18, color: p.confirm),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      s.skillsTitle,
                      style: TextStyle(
                        fontSize: 14.5,
                        fontWeight: FontWeight.w700,
                        color: p.text,
                      ),
                    ),
                  ),
                ],
              ),
              SizedBox(height: compact ? 10 : 12),
              Row(
                children: [
                  Expanded(
                    child: _KpiTile(
                      label: s.skillsPendingLabel,
                      value: '${evolve.skillsPending}',
                      valueColor: evolve.skillsPending > 0 ? p.confirm : p.text,
                      compact: compact,
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: _KpiTile(
                      label: s.skillsQuarantinedLabel,
                      value: '${evolve.skillsQuarantined}',
                      valueColor:
                          evolve.skillsQuarantined > 0 ? p.err : p.text,
                      compact: compact,
                    ),
                  ),
                ],
              ),
              SizedBox(height: compact ? 10 : 12),
              if (evolve.pendingSkills.isEmpty)
                Container(
                  padding: const EdgeInsets.all(12),
                  decoration: BoxDecoration(
                    color: p.surface2,
                    borderRadius: BorderRadius.circular(10),
                    border: Border.all(color: p.border),
                  ),
                  child: Text(
                    s.noPendingSkills,
                    style: TextStyle(fontSize: 12.5, color: p.textMuted),
                  ),
                )
              else
                for (var i = 0; i < evolve.pendingSkills.length; i++) ...[
                  _PendingSkillTile(
                    skill: evolve.pendingSkills[i],
                    bot: c.botBySlug(evolve.pendingSkills[i].botSlug),
                    lang: c.lang,
                  ),
                  if (i < evolve.pendingSkills.length - 1)
                    const SizedBox(height: 8),
                ],
            ],
          ),
        ),
        SizedBox(height: gap),

        // Memory & Ontology (kg.db)
        _PanelCard(
          compact: compact,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Icon(Icons.hub_outlined, size: 18, color: p.accent),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      s.ontologyTitle,
                      style: TextStyle(
                        fontSize: 14.5,
                        fontWeight: FontWeight.w700,
                        color: p.text,
                      ),
                    ),
                  ),
                ],
              ),
              SizedBox(height: compact ? 10 : 12),
              Row(
                children: [
                  Expanded(
                    child: _KpiTile(
                      label: s.entitiesLabel,
                      value: '${evolve.ontologyEntities}',
                      compact: compact,
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: _KpiTile(
                      label: s.edgesLabel,
                      value: '${evolve.ontologyEdges}',
                      compact: compact,
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: _KpiTile(
                      label: s.driftLabel,
                      value: '${driftPct.toStringAsFixed(1)}%',
                      valueColor: driftColor,
                      compact: compact,
                    ),
                  ),
                ],
              ),
              SizedBox(height: compact ? 10 : 12),
              Row(
                mainAxisAlignment: MainAxisAlignment.spaceBetween,
                children: [
                  Text(
                    'kg.db',
                    style: TextStyle(
                      fontSize: 12.5,
                      fontWeight: FontWeight.w600,
                      color: p.textSecondary,
                    ),
                  ),
                  Text(
                    '${mbUsed.toStringAsFixed(1)} MB / ${mbCap.toStringAsFixed(0)} MB',
                    style: TextStyle(fontSize: 12, color: p.textMuted),
                  ),
                ],
              ),
              const SizedBox(height: 6),
              ClipRRect(
                borderRadius: BorderRadius.circular(999),
                child: LinearProgressIndicator(
                  value: evolve.kgUsageFraction,
                  minHeight: 8,
                  backgroundColor: p.surface2,
                  color: kgBarColor,
                ),
              ),
            ],
          ),
        ),
        SizedBox(height: gap),

        // Screen Control Gate (CUA)
        _PanelCard(
          compact: compact,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Row(
                children: [
                  Icon(
                    Icons.verified_user_outlined,
                    size: 18,
                    color: evolve.cuaEnabled ? p.warn : p.ok,
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: Text(
                      s.cuaTitle,
                      style: TextStyle(
                        fontSize: 14.5,
                        fontWeight: FontWeight.w700,
                        color: p.text,
                      ),
                    ),
                  ),
                  _StatusPill(
                    label: s.cuaDisabledBadge,
                    fg: evolve.cuaEnabled ? p.warn : p.ok,
                    bg: evolve.cuaEnabled ? p.warnSoft : p.okSoft,
                  ),
                ],
              ),
              SizedBox(height: compact ? 10 : 12),
              _KpiTile(
                label: s.cuaDenialsLabel,
                value: '${evolve.cuaDenials}',
                compact: compact,
              ),
              const SizedBox(height: 10),
              Text(
                s.cuaDescription,
                style: TextStyle(
                  fontSize: 12.5,
                  height: 1.45,
                  color: p.textSecondary,
                ),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

class _TeamHeroCard extends StatelessWidget {
  const _TeamHeroCard({
    required this.enabled,
    required this.hostName,
    required this.botCount,
    required this.strings,
    required this.compact,
  });

  final bool enabled;
  final String hostName;
  final int botCount;
  final AppStrings strings;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final radius = compact ? 12.0 : 16.0;

    return Container(
      clipBehavior: Clip.antiAlias,
      decoration: BoxDecoration(
        color: p.surface,
        borderRadius: BorderRadius.circular(radius),
        border: Border.all(color: p.border),
      ),
      child: LayoutBuilder(
        builder: (context, constraints) {
          final wide = constraints.maxWidth >= 560;
          final artwork = Image.asset(
            'assets/art/team.webp',
            fit: BoxFit.cover,
            width: wide ? 240 : double.infinity,
            height: wide ? 148 : 136,
            errorBuilder: (_, __, ___) => Container(
              width: wide ? 240 : double.infinity,
              height: wide ? 148 : 136,
              color: p.accentSoft,
              alignment: Alignment.center,
              child: Icon(Icons.groups_2_rounded, size: 42, color: p.accent),
            ),
          );

          final info = Padding(
            padding: EdgeInsets.all(compact ? 12 : 16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisAlignment: MainAxisAlignment.center,
              children: [
                Wrap(
                  spacing: 6,
                  runSpacing: 6,
                  children: [
                    _StatusPill(
                      label:
                          enabled ? strings.teamEnabled : strings.teamDisabled,
                      fg: enabled ? p.ok : p.textMuted,
                      bg: enabled ? p.okSoft : p.surface2,
                    ),
                    _StatusPill(
                      label: '${strings.teamHostPrefix}: $hostName',
                      fg: p.accent,
                      bg: p.accentSoft,
                    ),
                  ],
                ),
                const SizedBox(height: 10),
                Text(
                  '$botCount ${strings.filterBots}',
                  style: TextStyle(
                    fontSize: 18,
                    fontWeight: FontWeight.w800,
                    letterSpacing: -0.3,
                    color: p.text,
                  ),
                ),
                const SizedBox(height: 4),
                Text(
                  strings.routePreviewHint,
                  style: TextStyle(
                    fontSize: 12.5,
                    height: 1.4,
                    color: p.textMuted,
                  ),
                ),
              ],
            ),
          );

          if (wide) {
            return Row(
              children: [
                artwork,
                Expanded(child: info),
              ],
            );
          }
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [artwork, info],
          );
        },
      ),
    );
  }
}

class _BotRosterCard extends StatelessWidget {
  const _BotRosterCard({
    required this.bot,
    required this.isHost,
    required this.lang,
    required this.strings,
    required this.compact,
  });

  final BotInfo bot;
  final bool isHost;
  final AppLang lang;
  final AppStrings strings;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final radius = compact ? 10.0 : 12.0;
    final isWrite = bot.access == 'worktree-write' ||
        bot.access == 'write' ||
        bot.access == 'full';

    return Container(
      padding: EdgeInsets.all(compact ? 10 : 12),
      decoration: BoxDecoration(
        color: p.surface,
        borderRadius: BorderRadius.circular(radius),
        border: Border.all(
          color: isHost ? p.accent.withValues(alpha: 0.45) : p.border,
        ),
      ),
      child: Row(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          _MiniAvatar(bot: bot, fallback: bot.displayName(lang), size: 42),
          const SizedBox(width: 10),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Flexible(
                      child: Text(
                        bot.displayName(lang),
                        style: TextStyle(
                          fontSize: 14,
                          fontWeight: FontWeight.w700,
                          color: p.text,
                        ),
                        overflow: TextOverflow.ellipsis,
                      ),
                    ),
                    const SizedBox(width: 6),
                    Text(
                      '@${bot.slug}',
                      style: TextStyle(fontSize: 11.5, color: p.textMuted),
                      overflow: TextOverflow.ellipsis,
                    ),
                  ],
                ),
                if (bot.description.isNotEmpty) ...[
                  const SizedBox(height: 3),
                  Text(
                    bot.description,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 12.5,
                      height: 1.35,
                      color: p.textSecondary,
                    ),
                  ),
                ],
                const SizedBox(height: 7),
                Wrap(
                  spacing: 5,
                  runSpacing: 5,
                  children: [
                    _StatusPill(
                      label: strings.accessLabel(bot.access),
                      fg: isWrite ? p.warn : p.textSecondary,
                      bg: isWrite ? p.warnSoft : p.surface2,
                    ),
                    if (isHost)
                      _StatusPill(
                        label: strings.leadsTeam,
                        fg: p.accent,
                        bg: p.accentSoft,
                      ),
                    if (bot.paused)
                      _StatusPill(
                        label: strings.botPaused,
                        fg: p.err,
                        bg: p.errSoft,
                      ),
                  ],
                ),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

class _PendingSkillTile extends StatelessWidget {
  const _PendingSkillTile({
    required this.skill,
    required this.bot,
    required this.lang,
  });

  final PendingSkill skill;
  final BotInfo? bot;
  final AppLang lang;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final botLabel = bot?.displayName(lang) ?? skill.botSlug;
    return Container(
      padding: const EdgeInsets.all(11),
      decoration: BoxDecoration(
        color: p.confirmSoft,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: p.confirmBorder),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Row(
            children: [
              _MiniAvatar(bot: bot, fallback: botLabel, size: 24),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  skill.name,
                  style: TextStyle(
                    fontSize: 13,
                    fontWeight: FontWeight.w700,
                    color: p.text,
                  ),
                  overflow: TextOverflow.ellipsis,
                ),
              ),
              if (skill.shortHash.isNotEmpty)
                Container(
                  padding: const EdgeInsets.symmetric(
                    horizontal: 6,
                    vertical: 2,
                  ),
                  decoration: BoxDecoration(
                    color: p.surface.withValues(alpha: 0.8),
                    borderRadius: BorderRadius.circular(6),
                    border: Border.all(color: p.border),
                  ),
                  child: Text(
                    skill.shortHash,
                    style: TextStyle(
                      fontSize: 10.5,
                      fontFamily: 'monospace',
                      color: p.textSecondary,
                    ),
                  ),
                ),
            ],
          ),
          if (botLabel.isNotEmpty) ...[
            const SizedBox(height: 4),
            Text(
              botLabel,
              style: TextStyle(
                fontSize: 11.5,
                fontWeight: FontWeight.w600,
                color: p.confirm,
              ),
            ),
          ],
          if (skill.summary.isNotEmpty) ...[
            const SizedBox(height: 4),
            Text(
              skill.summary,
              style: TextStyle(
                fontSize: 12.5,
                height: 1.35,
                color: p.textSecondary,
              ),
            ),
          ],
        ],
      ),
    );
  }
}

class _SegmentedTabs extends StatelessWidget {
  const _SegmentedTabs({
    required this.index,
    required this.labels,
    required this.onChanged,
    required this.compact,
  });

  final int index;
  final List<String> labels;
  final ValueChanged<int> onChanged;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    return Container(
      padding: const EdgeInsets.all(4),
      decoration: BoxDecoration(
        color: p.surface2,
        borderRadius: BorderRadius.circular(compact ? 10 : 12),
        border: Border.all(color: p.border),
      ),
      child: Row(
        children: [
          for (var i = 0; i < labels.length; i++)
            Expanded(
              child: GestureDetector(
                onTap: () => onChanged(i),
                child: AnimatedContainer(
                  duration: const Duration(milliseconds: 140),
                  padding: EdgeInsets.symmetric(
                    vertical: compact ? 8 : 10,
                    horizontal: 8,
                  ),
                  decoration: BoxDecoration(
                    color: i == index ? p.surface : Colors.transparent,
                    borderRadius: BorderRadius.circular(compact ? 7 : 9),
                    border: i == index ? Border.all(color: p.border) : null,
                  ),
                  alignment: Alignment.center,
                  child: Text(
                    labels[i],
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      fontSize: 13,
                      fontWeight:
                          i == index ? FontWeight.w700 : FontWeight.w500,
                      color: i == index ? p.text : p.textMuted,
                    ),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

class _ModeSelectorBar extends StatelessWidget {
  const _ModeSelectorBar({
    required this.options,
    required this.selectedValue,
    required this.enabled,
    required this.onSelected,
    required this.compact,
  });

  final List<(String, String)> options;
  final String selectedValue;
  final bool enabled;
  final ValueChanged<String> onSelected;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    return Opacity(
      opacity: enabled ? 1.0 : 0.6,
      child: Container(
        padding: const EdgeInsets.all(4),
        decoration: BoxDecoration(
          color: p.surface2,
          borderRadius: BorderRadius.circular(compact ? 8 : 10),
          border: Border.all(color: p.border),
        ),
        child: Row(
          children: [
            for (final (value, label) in options)
              Expanded(
                child: InkWell(
                  borderRadius: BorderRadius.circular(compact ? 6 : 8),
                  onTap: enabled ? () => onSelected(value) : null,
                  child: Container(
                    padding: EdgeInsets.symmetric(
                      vertical: compact ? 7 : 9,
                      horizontal: 4,
                    ),
                    decoration: BoxDecoration(
                      color: selectedValue == value
                          ? p.surface
                          : Colors.transparent,
                      borderRadius: BorderRadius.circular(compact ? 6 : 8),
                      border: selectedValue == value
                          ? Border.all(color: p.accent.withValues(alpha: 0.45))
                          : null,
                    ),
                    alignment: Alignment.center,
                    child: Text(
                      label,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        fontSize: 12.5,
                        fontWeight: selectedValue == value
                            ? FontWeight.w700
                            : FontWeight.w500,
                        color:
                            selectedValue == value ? p.accent : p.textSecondary,
                      ),
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

class _PanelCard extends StatelessWidget {
  const _PanelCard({required this.compact, required this.child});

  final bool compact;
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
      child: child,
    );
  }
}

class _KpiTile extends StatelessWidget {
  const _KpiTile({
    required this.label,
    required this.value,
    this.valueColor,
    required this.compact,
  });

  final String label;
  final String value;
  final Color? valueColor;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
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
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            label,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: TextStyle(fontSize: 11.5, color: p.textMuted),
          ),
          const SizedBox(height: 2),
          Text(
            value,
            style: TextStyle(
              fontSize: compact ? 16 : 18,
              fontWeight: FontWeight.w800,
              color: valueColor ?? p.text,
            ),
          ),
        ],
      ),
    );
  }
}

class _StatusPill extends StatelessWidget {
  const _StatusPill({
    required this.label,
    required this.fg,
    required this.bg,
  });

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
