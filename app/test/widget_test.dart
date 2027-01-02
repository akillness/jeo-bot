import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:jeobts_app/main.dart';
import 'package:jeobts_app/models/models.dart';
import 'package:jeobts_app/services/jeobts_api.dart';
import 'package:jeobts_app/state/app_controller.dart';
import 'package:jeobts_app/theme/viewport_profile.dart';
import 'package:shared_preferences/shared_preferences.dart';

void main() {
  setUp(() {
    SharedPreferences.setMockInitialValues({});
  });

  test('JeoBtsApi parses pairing link and enforces HTTPS on remote hosts', () {
    final parsed = JeoBtsApi.parsePairingInput(
      'https://my-mac.ts.net/#pair=ABCDE-FGHIJ',
    );
    expect(parsed.baseUrl, 'https://my-mac.ts.net');
    expect(parsed.code, 'ABCDE-FGHIJ');

    expect(JeoBtsApi.isValidBaseUrl('http://example.com'), isFalse);
    expect(JeoBtsApi.isValidBaseUrl('https://my-mac.ts.net'), isTrue);
    expect(JeoBtsApi.isValidBaseUrl('http://127.0.0.1:4789'), isTrue);
    expect(JeoBtsApi.isLoopbackUrl('http://127.0.0.1:4789'), isTrue);
    expect(JeoBtsApi.isLoopbackUrl('https://my-mac.ts.net'), isFalse);
  });

  testWidgets('Desktop Demo Mode renders 8 bots and sends message to jeo',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(() {
      tester.view.resetPhysicalSize();
      tester.view.resetDevicePixelRatio();
    });

    final controller = AppController();
    addTearDown(controller.dispose);
    await tester.pumpWidget(JeoBtsApp(controller: controller));
    await tester.pumpAndSettle();

    expect(controller.connection.isDemo, isTrue);
    expect(controller.bots.length, 8);
    expect(tester.takeException(), isNull);

    // Ensure Jeo (제오) is selected in the desktop sidebar and all starter bots exist.
    final expectedKoNames = [
      '제오',
      '누비',
      '달칵',
      '꼼',
      '톡',
      '재깍',
      '메모',
      '픽셀',
    ];
    for (final name in expectedKoNames) {
      expect(
        controller.bots.any((b) => b.displayName(AppLang.ko) == name),
        isTrue,
        reason: 'Missing starter bot $name in demo mode',
      );
    }

    await tester.tap(find.text('제오').first);
    await tester.pumpAndSettle();
    expect(controller.activeTarget?.id, 'jeo');

    const prompt = '출시 계획을 세우고 보안 리뷰도 함께 정리해줘';
    await tester.enterText(find.byType(TextField).last, prompt);
    await tester.pump();
    await tester.tap(find.byTooltip(controller.strings.send));
    await tester.pumpAndSettle();

    expect(find.text(prompt), findsOneWidget);
    final jeoReplies = controller.activeMessages
        .where((m) => m.prompt == prompt && m.output.isNotEmpty)
        .toList();
    expect(jeoReplies, isNotEmpty);
    expect(tester.takeException(), isNull);
  });

  testWidgets('Mobile NavigationBar switches to Activity and approves task',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(() {
      tester.view.resetPhysicalSize();
      tester.view.resetDevicePixelRatio();
    });

    final controller = AppController();
    controller.setLang(AppLang.en);
    addTearDown(controller.dispose);
    await tester.pumpWidget(JeoBtsApp(controller: controller));
    await tester.pumpAndSettle();

    expect(find.byType(NavigationBar), findsOneWidget);
    final initialWaiting = controller.waitingCount;
    expect(initialWaiting, greaterThan(0));

    await tester.tap(find.text('Activity'));
    await tester.pumpAndSettle();

    expect(find.text('Waits for you'), findsOneWidget);
    expect(find.text('[1] Go ahead'), findsOneWidget);

    await tester.tap(find.text('[1] Go ahead'));
    await tester.pumpAndSettle();

    expect(controller.waitingCount, initialWaiting - 1);
    expect(tester.takeException(), isNull);
  });

  testWidgets('Settings switches language KO <-> EN and theme Light <-> Dark',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(() {
      tester.view.resetPhysicalSize();
      tester.view.resetDevicePixelRatio();
    });

    final controller = AppController();
    addTearDown(controller.dispose);
    await tester.pumpWidget(JeoBtsApp(controller: controller));
    await tester.pumpAndSettle();

    // Open Settings (starts in Korean by default).
    await tester.tap(find.text('설정'));
    await tester.pumpAndSettle();
    await tester.scrollUntilVisible(
      find.text('화면 및 언어'),
      250,
      scrollable: find
          .descendant(
            of: find.byType(ListView).last,
            matching: find.byType(Scrollable),
          )
          .first,
    );
    await tester.pumpAndSettle();
    expect(find.text('화면 및 언어'), findsOneWidget);

    // Switch KO -> EN.
    final langEn = find.byKey(const Key('lang_en'));
    await tester.ensureVisible(langEn);
    await tester.pumpAndSettle();
    await tester.tap(langEn);
    await tester.pumpAndSettle();
    expect(controller.lang, AppLang.en);
    expect(find.text('Appearance & Language'), findsOneWidget);
    expect(find.text('Settings'), findsWidgets);

    // Switch Light -> Dark -> Light.
    final themeLight = find.byKey(const Key('theme_light'));
    await tester.ensureVisible(themeLight);
    await tester.pumpAndSettle();
    await tester.tap(themeLight);
    await tester.pumpAndSettle();
    expect(controller.themeMode, ThemeMode.light);

    final themeDark = find.byKey(const Key('theme_dark'));
    await tester.ensureVisible(themeDark);
    await tester.pumpAndSettle();
    await tester.tap(themeDark);
    await tester.pumpAndSettle();
    expect(controller.themeMode, ThemeMode.dark);

    // Switch EN -> KO.
    final langKo = find.byKey(const Key('lang_ko'));
    await tester.ensureVisible(langKo);
    await tester.pumpAndSettle();
    await tester.tap(langKo);
    await tester.pumpAndSettle();
    expect(controller.lang, AppLang.ko);
    expect(find.text('화면 및 언어'), findsOneWidget);
    expect(tester.takeException(), isNull);
  });

  test(
      'jeobts:// pairing URI, private LAN/Tailscale URL policy, transport classification',
      () {
    final deepLink = JeoBtsApi.parsePairingInput(
      'jeobts://pair?server=http%3A%2F%2F100.64.1.20%3A4789&code=ZXCVB-NMASQ&name=Studio%20Mac&os=macos',
    );
    expect(deepLink.baseUrl, 'http://100.64.1.20:4789');
    expect(deepLink.code, 'ZXCVB-NMASQ');
    expect(deepLink.hostName, 'Studio Mac');
    expect(deepLink.hostOs, HostOsKind.macos);

    final rebuilt = JeoBtsApi.buildJeobtsPairUri(
      baseUrl: 'http://192.168.1.20:4789',
      code: 'ABCDE-12345',
      name: 'Desk Win',
      os: HostOsKind.windows,
    );
    final roundTrip = JeoBtsApi.parsePairingInput(rebuilt);
    expect(roundTrip.baseUrl, 'http://192.168.1.20:4789');
    expect(roundTrip.code, 'ABCDE-12345');
    expect(roundTrip.hostName, 'Desk Win');
    expect(roundTrip.hostOs, HostOsKind.windows);

    // Private LAN, Tailscale CGNAT, and IPv6 ULA allowed over http://.
    expect(JeoBtsApi.isPrivateNetworkUrl('http://192.168.1.20:4789'), isTrue);
    expect(JeoBtsApi.isPrivateNetworkUrl('http://100.64.1.20:4789'), isTrue);
    expect(
      JeoBtsApi.isPrivateNetworkUrl('http://[fd7a:115c:a1e0::1]:4789'),
      isTrue,
    );
    expect(JeoBtsApi.isValidBaseUrl('http://192.168.1.20:4789'), isTrue);
    expect(JeoBtsApi.isValidBaseUrl('http://100.64.1.20:4789'), isTrue);
    expect(
      JeoBtsApi.isValidBaseUrl('http://[fd7a:115c:a1e0::1]:4789'),
      isTrue,
    );

    // Public cleartext http:// remains strictly rejected.
    expect(JeoBtsApi.isPrivateNetworkUrl('http://example.com'), isFalse);
    expect(JeoBtsApi.isValidBaseUrl('http://example.com'), isFalse);
    expect(JeoBtsApi.isValidBaseUrl('http://192.168.1.evil.com'), isFalse);

    // Transport classification.
    expect(
      JeoBtsApi.classifyTransport('http://127.0.0.1:4789'),
      HostTransportKind.local,
    );
    expect(
      JeoBtsApi.classifyTransport('http://192.168.1.20:4789'),
      HostTransportKind.lan,
    );
    expect(
      JeoBtsApi.classifyTransport('http://100.64.1.20:4789'),
      HostTransportKind.tailscale,
    );
    expect(
      JeoBtsApi.classifyTransport('http://[fd7a:115c:a1e0::1]:4789'),
      HostTransportKind.tailscale,
    );
    expect(
      JeoBtsApi.classifyTransport('https://my-mac.ts.net'),
      HostTransportKind.tailscale,
    );
    expect(
      JeoBtsApi.classifyTransport('https://jeo.example.com'),
      HostTransportKind.https,
    );
  });

  testWidgets('ViewportProfile breakpoints and tablet NavigationRail layout',
      (WidgetTester tester) async {
    expect(
      ViewportProfile.resolve(width: 360, mode: ViewportMode.auto)
          .viewportClass,
      ViewportClass.compactPhone,
    );
    expect(
      ViewportProfile.resolve(width: 390, mode: ViewportMode.auto)
          .viewportClass,
      ViewportClass.compactPhone,
    );
    expect(
      ViewportProfile.resolve(width: 430, mode: ViewportMode.auto)
          .viewportClass,
      ViewportClass.largePhone,
    );
    expect(
      ViewportProfile.resolve(width: 768, mode: ViewportMode.auto)
          .viewportClass,
      ViewportClass.tablet,
    );
    expect(
      ViewportProfile.resolve(width: 1280, mode: ViewportMode.auto)
          .viewportClass,
      ViewportClass.desktop,
    );

    tester.view.physicalSize = const Size(768, 1024);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(() {
      tester.view.resetPhysicalSize();
      tester.view.resetDevicePixelRatio();
    });

    final controller = AppController();
    addTearDown(controller.dispose);
    await tester.pumpWidget(JeoBtsApp(controller: controller));
    await tester.pumpAndSettle();

    expect(find.byType(NavigationRail), findsOneWidget);
    expect(find.byType(NavigationBar), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets(
      'Mobile Linked Viewport mode on desktop switches preset and exits cleanly',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1440, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(() {
      tester.view.resetPhysicalSize();
      tester.view.resetDevicePixelRatio();
    });

    final controller = AppController();
    addTearDown(controller.dispose);
    await tester.pumpWidget(JeoBtsApp(controller: controller));
    await tester.pumpAndSettle();

    // Enter mobileLinked via sidebar toggle button.
    await tester.tap(find.byKey(const Key('btn_toggle_mobile_viewport')));
    await tester.pumpAndSettle();

    expect(controller.viewportMode, ViewportMode.mobileLinked);
    expect(find.byKey(const Key('mobile_viewport_frame_box')), findsOneWidget);
    expect(find.byType(NavigationBar), findsOneWidget);
    expect(tester.takeException(), isNull);

    // Switch preset to Android Compact 360x800 and verify frame box resizes cleanly.
    controller.setMobilePreset(MobileResolutionPreset.androidCompact);
    await tester.pumpAndSettle();

    final frameSize =
        tester.getSize(find.byKey(const Key('mobile_viewport_frame_box')));
    expect(frameSize.width, 360);
    expect(frameSize.height, 800);
    expect(tester.takeException(), isNull);

    // Exit back to Full Desktop.
    await tester.tap(find.byKey(const Key('btn_exit_mobile_viewport')));
    await tester.pumpAndSettle();

    expect(controller.viewportMode, ViewportMode.desktop);
    expect(find.byKey(const Key('mobile_viewport_frame_box')), findsNothing);
    expect(find.byType(NavigationBar), findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets(
      'SavedHostEnvironment persists without secrets and MobileLinkPanel generates Demo QR',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(1280, 800);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(() {
      tester.view.resetPhysicalSize();
      tester.view.resetDevicePixelRatio();
    });

    final controller = AppController();
    addTearDown(controller.dispose);

    const saved = SavedHostEnvironment(
      id: 'lan-mac',
      name: 'Studio Mac',
      baseUrl: 'http://192.168.1.20:4789',
      osKind: HostOsKind.macos,
      transport: HostTransportKind.lan,
      mode: ConnectionMode.pairedDevice,
      deviceLabel: 'My iPhone',
      lastConnectedAt: '2027-01-02T04:00:00Z',
    );
    await controller.saveHostEnvironment(saved);
    expect(controller.savedHosts.length, 1);

    final jsonMap = saved.toJson();
    expect(jsonMap.containsKey('token'), isFalse);
    expect(jsonMap.containsKey('cookie'), isFalse);
    expect(jsonMap.containsKey('csrf'), isFalse);
    expect(jsonMap.containsKey('csrf_token'), isFalse);

    final prefs = await SharedPreferences.getInstance();
    final rawStored = prefs.getString('jeobts.saved_hosts') ?? '';
    expect(rawStored, contains('192.168.1.20'));
    expect(rawStored, isNot(contains('token')));
    expect(rawStored, isNot(contains('cookie')));
    expect(rawStored, isNot(contains('csrf')));

    await controller.removeSavedHost('lan-mac');
    expect(controller.savedHosts, isEmpty);

    // Verify MobileLinkPanel renders in Settings and generates a Demo QR offer.
    await tester.pumpWidget(JeoBtsApp(controller: controller));
    await tester.pumpAndSettle();

    await tester.tap(find.text('설정'));
    await tester.pumpAndSettle();

    final genBtn = find.byKey(const Key('btn_generate_pair_qr'));
    await tester.ensureVisible(genBtn);
    await tester.pumpAndSettle();
    await tester.tap(genBtn);
    await tester.pumpAndSettle();

    expect(controller.pairOffer, isNotNull);
    expect(controller.pairOffer!.jeobtsUri, startsWith('jeobts://pair?'));
    expect(find.byKey(const Key('pair_qr_matrix')), findsOneWidget);
    expect(find.textContaining('jeobts://pair?'), findsWidgets);
    expect(tester.takeException(), isNull);
  });
}
