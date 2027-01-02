import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import '../l10n/strings.dart';
import '../models/models.dart';
import '../services/jeobts_api.dart';
import '../state/app_controller.dart';
import '../theme/jeobts_theme.dart';

/// Card displaying QR pairing offer generation, `jeobts://pair?...` deep-link
/// copy controls, and paired device management with revoke actions.
class MobileLinkPanel extends StatefulWidget {
  const MobileLinkPanel({
    super.key,
    required this.controller,
  });

  final AppController controller;

  @override
  State<MobileLinkPanel> createState() => _MobileLinkPanelState();
}

class _MobileLinkPanelState extends State<MobileLinkPanel> {
  @override
  void initState() {
    super.initState();
    final c = widget.controller;
    if (!c.connection.isDemo && c.pairedDevices.isEmpty && !c.pairingBusy) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) {
          c.loadPairingStatus();
        }
      });
    }
  }

  Future<void> _copy(String value) async {
    final trimmed = value.trim();
    if (trimmed.isEmpty) return;
    await Clipboard.setData(ClipboardData(text: trimmed));
    widget.controller.showToast(widget.controller.strings.copiedToast);
  }

  @override
  Widget build(BuildContext context) {
    final c = widget.controller;
    final s = c.strings;
    final p = context.palette;
    final compact = c.compactDensity;
    final offer = c.pairOffer;
    final hostOs = AppController.localHostOs();
    final transport = JeoBtsApi.classifyTransport(c.connection.baseUrl);
    final canManageLive = c.connection.isDemo || c.connection.isOwner;

    return Container(
      padding: EdgeInsets.all(compact ? 12 : 16),
      decoration: BoxDecoration(
        color: p.surface,
        borderRadius: BorderRadius.circular(compact ? 10 : 14),
        border: Border.all(color: p.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          // Header
          Row(
            children: [
              Icon(Icons.qr_code_2_rounded, size: 19, color: p.accent),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  s.mobileLinkTitle,
                  style: TextStyle(
                    fontSize: 15,
                    fontWeight: FontWeight.w700,
                    color: p.text,
                  ),
                ),
              ),
              _MetaChip(
                icon: switch (hostOs) {
                  HostOsKind.macos => Icons.laptop_mac_rounded,
                  HostOsKind.windows => Icons.desktop_windows_rounded,
                  HostOsKind.linux => Icons.terminal_rounded,
                  HostOsKind.other => Icons.computer_rounded,
                },
                label: '${hostOs.displayLabel} · ${transport.displayLabel}',
                fg: p.textSecondary,
                bg: p.surface2,
                border: p.border,
              ),
            ],
          ),
          const SizedBox(height: 5),
          Text(
            s.mobileLinkSubtitle,
            style: TextStyle(
              fontSize: 12.5,
              height: 1.4,
              color: p.textMuted,
            ),
          ),
          SizedBox(height: compact ? 10 : 14),

          // Generate / Rotate button
          Wrap(
            spacing: 8,
            runSpacing: 8,
            crossAxisAlignment: WrapCrossAlignment.center,
            children: [
              FilledButton.icon(
                key: const Key('btn_generate_pair_qr'),
                onPressed: (!canManageLive || c.pairingBusy)
                    ? null
                    : () => c.generatePairOffer(hostOs: hostOs),
                icon: c.pairingBusy
                    ? const SizedBox(
                        width: 15,
                        height: 15,
                        child: CircularProgressIndicator(
                          strokeWidth: 2,
                          color: Colors.white,
                        ),
                      )
                    : Icon(
                        offer == null
                            ? Icons.qr_code_rounded
                            : Icons.refresh_rounded,
                        size: 17,
                      ),
                label: Text(
                  offer == null ? s.generatePairQr : s.rotatePairQr,
                  style: const TextStyle(fontWeight: FontWeight.w700),
                ),
              ),
              if (!canManageLive)
                Text(
                  s.localOnlyNote,
                  style: TextStyle(fontSize: 11.5, color: p.textMuted),
                ),
            ],
          ),

          if (c.pairingError != null && c.pairingError!.isNotEmpty) ...[
            const SizedBox(height: 10),
            Container(
              padding: const EdgeInsets.all(10),
              decoration: BoxDecoration(
                color: p.errSoft,
                borderRadius: BorderRadius.circular(8),
                border: Border.all(color: p.err.withValues(alpha: 0.3)),
              ),
              child: Text(
                c.pairingError!,
                style: TextStyle(fontSize: 12, color: p.err),
              ),
            ),
          ],

          // Active QR Offer
          if (offer != null) ...[
            SizedBox(height: compact ? 12 : 14),
            _OfferCard(
              offer: offer,
              isDemo: c.connection.isDemo,
              strings: s,
              onCopy: _copy,
            ),
          ],

          // Paired Devices
          SizedBox(height: compact ? 12 : 16),
          Divider(color: p.border, height: 1),
          SizedBox(height: compact ? 10 : 12),
          Row(
            children: [
              Icon(Icons.devices_rounded, size: 16, color: p.textSecondary),
              const SizedBox(width: 6),
              Text(
                s.pairedDevicesTitle,
                style: TextStyle(
                  fontSize: 13,
                  fontWeight: FontWeight.w700,
                  color: p.text,
                ),
              ),
            ],
          ),
          const SizedBox(height: 8),
          if (c.pairedDevices.isEmpty)
            Text(
              s.noPairedDevices,
              style: TextStyle(fontSize: 12.5, color: p.textMuted),
            )
          else
            Column(
              children: [
                for (var i = 0; i < c.pairedDevices.length; i++) ...[
                  _PairedDeviceRow(
                    device: c.pairedDevices[i],
                    strings: s,
                    busy: c.pairingBusy,
                    canRevoke: canManageLive || c.pairedDevices[i].isCurrent,
                    onRevoke: () =>
                        c.revokePairedDevice(c.pairedDevices[i].id),
                  ),
                  if (i < c.pairedDevices.length - 1) const SizedBox(height: 8),
                ],
              ],
            ),
        ],
      ),
    );
  }
}

class _OfferCard extends StatelessWidget {
  const _OfferCard({
    required this.offer,
    required this.isDemo,
    required this.strings,
    required this.onCopy,
  });

  final PairOffer offer;
  final bool isDemo;
  final AppStrings strings;
  final ValueChanged<String> onCopy;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final mins = (offer.expiresInSecs / 60).ceil().clamp(1, 60);

    return Container(
      padding: const EdgeInsets.all(14),
      decoration: BoxDecoration(
        color: p.surface2,
        borderRadius: BorderRadius.circular(12),
        border: Border.all(color: p.border),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (offer.qrRows.isNotEmpty) ...[
            Center(
              child: Container(
                padding: const EdgeInsets.all(12),
                decoration: BoxDecoration(
                  color: Colors.white,
                  borderRadius: BorderRadius.circular(12),
                  border: Border.all(color: p.border),
                ),
                child: CustomPaint(
                  key: const Key('pair_qr_matrix'),
                  size: const Size.square(168),
                  painter: _QrMatrixPainter(rows: offer.qrRows),
                ),
              ),
            ),
            const SizedBox(height: 12),
          ],
          Center(
            child: SelectableText(
              offer.code,
              style: TextStyle(
                fontSize: 20,
                fontWeight: FontWeight.w800,
                letterSpacing: 1.6,
                fontFamily: 'monospace',
                color: p.text,
              ),
            ),
          ),
          const SizedBox(height: 4),
          Center(
            child: Text(
              strings.expiresInMinutes(mins),
              style: TextStyle(fontSize: 12, color: p.textMuted),
            ),
          ),
          if (isDemo) ...[
            const SizedBox(height: 6),
            Center(
              child: Text(
                strings.demoQrHint,
                textAlign: TextAlign.center,
                style: TextStyle(
                  fontSize: 11.5,
                  color: p.warn,
                  fontWeight: FontWeight.w600,
                ),
              ),
            ),
          ],
          const SizedBox(height: 10),
          SelectableText(
            offer.jeobtsUri,
            textAlign: TextAlign.center,
            style: TextStyle(
              fontSize: 11,
              fontFamily: 'monospace',
              color: p.textSecondary,
            ),
          ),
          const SizedBox(height: 12),
          Wrap(
            alignment: WrapAlignment.center,
            spacing: 8,
            runSpacing: 8,
            children: [
              OutlinedButton.icon(
                key: const Key('btn_copy_jeobts_uri'),
                onPressed: () => onCopy(offer.jeobtsUri),
                icon: const Icon(Icons.link_rounded, size: 16),
                label: Text(strings.copyJeobtsUri),
              ),
              OutlinedButton.icon(
                key: const Key('btn_copy_pair_url'),
                onPressed: () => onCopy(offer.url),
                icon: const Icon(Icons.public_rounded, size: 16),
                label: Text(strings.copyPairUrl),
              ),
              OutlinedButton.icon(
                key: const Key('btn_copy_pair_code'),
                onPressed: () => onCopy(offer.code),
                icon: const Icon(Icons.copy_rounded, size: 16),
                label: Text(strings.copyPairCode),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _PairedDeviceRow extends StatelessWidget {
  const _PairedDeviceRow({
    required this.device,
    required this.strings,
    required this.busy,
    required this.canRevoke,
    required this.onRevoke,
  });

  final PairedDeviceInfo device;
  final AppStrings strings;
  final bool busy;
  final bool canRevoke;
  final VoidCallback onRevoke;

  @override
  Widget build(BuildContext context) {
    final p = context.palette;
    final label = device.label.trim().isNotEmpty ? device.label : device.id;

    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
      decoration: BoxDecoration(
        color: p.surface2,
        borderRadius: BorderRadius.circular(10),
        border: Border.all(color: p.border),
      ),
      child: Row(
        children: [
          Icon(Icons.phone_iphone_rounded, size: 18, color: p.textSecondary),
          const SizedBox(width: 9),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Wrap(
                  spacing: 6,
                  runSpacing: 4,
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    Text(
                      label,
                      style: TextStyle(
                        fontSize: 13,
                        fontWeight: FontWeight.w700,
                        color: p.text,
                      ),
                    ),
                    if (device.isCurrent)
                      _MetaChip(
                        label: strings.currentDeviceBadge,
                        fg: p.ok,
                        bg: p.okSoft,
                        border: p.ok.withValues(alpha: 0.28),
                      ),
                  ],
                ),
                if (device.lastSeen.isNotEmpty || device.expiresAt.isNotEmpty)
                  Text(
                    [
                      if (device.lastSeen.isNotEmpty) device.lastSeen,
                      if (device.expiresAt.isNotEmpty) 'exp: ${device.expiresAt}',
                    ].join(' · '),
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(fontSize: 11.5, color: p.textMuted),
                  ),
              ],
            ),
          ),
          if (canRevoke)
            TextButton(
              onPressed: busy ? null : onRevoke,
              style: TextButton.styleFrom(
                foregroundColor: p.err,
                visualDensity: VisualDensity.compact,
                minimumSize: const Size(0, 32),
              ),
              child: Text(
                strings.revokeDevice,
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

class _MetaChip extends StatelessWidget {
  const _MetaChip({
    this.icon,
    required this.label,
    required this.fg,
    required this.bg,
    required this.border,
  });

  final IconData? icon;
  final String label;
  final Color fg;
  final Color bg;
  final Color border;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 3),
      decoration: BoxDecoration(
        color: bg,
        borderRadius: BorderRadius.circular(999),
        border: Border.all(color: border),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (icon != null) ...[
            Icon(icon, size: 12.5, color: fg),
            const SizedBox(width: 4),
          ],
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
    );
  }
}

/// Pure-Flutter QR matrix painter expecting equal-length rows of `'1'`/`'#'`.
class _QrMatrixPainter extends CustomPainter {
  const _QrMatrixPainter({required this.rows});

  final List<String> rows;

  @override
  void paint(Canvas canvas, Size size) {
    if (rows.isEmpty) return;
    final rowCount = rows.length;
    var colCount = 0;
    for (final row in rows) {
      if (row.length > colCount) colCount = row.length;
    }
    if (colCount == 0) return;

    final paint = Paint()
      ..color = const Color(0xFF0A0A0A)
      ..style = PaintingStyle.fill;

    final cellW = size.width / colCount;
    final cellH = size.height / rowCount;

    for (var r = 0; r < rowCount; r++) {
      final row = rows[r];
      for (var c = 0; c < row.length; c++) {
        final ch = row[c];
        if (ch == '1' || ch == '#' || ch == 'X' || ch == 'x' || ch == '█') {
          canvas.drawRect(
            Rect.fromLTWH(
              c * cellW,
              r * cellH,
              cellW + 0.35,
              cellH + 0.35,
            ),
            paint,
          );
        }
      }
    }
  }

  @override
  bool shouldRepaint(covariant _QrMatrixPainter oldDelegate) {
    if (identical(oldDelegate.rows, rows)) return false;
    if (oldDelegate.rows.length != rows.length) return true;
    for (var i = 0; i < rows.length; i++) {
      if (oldDelegate.rows[i] != rows[i]) return true;
    }
    return false;
  }
}
