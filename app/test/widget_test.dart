import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:jeobts_app/main.dart';
import 'package:jeobts_app/models/models.dart';
import 'package:jeobts_app/services/jeobts_api.dart';
import 'package:jeobts_app/state/app_controller.dart';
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
}
