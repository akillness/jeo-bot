import 'dart:async';

import 'package:flutter/material.dart';

import 'screens/home_shell.dart';
import 'state/app_controller.dart';
import 'theme/jeobts_theme.dart';

void main() {
  WidgetsFlutterBinding.ensureInitialized();
  final controller = AppController();
  unawaited(controller.loadPrefs());
  runApp(JeoBtsApp(controller: controller));
}

class JeoBtsApp extends StatefulWidget {
  const JeoBtsApp({super.key, this.controller});

  final AppController? controller;

  @override
  State<JeoBtsApp> createState() => _JeoBtsAppState();
}

class _JeoBtsAppState extends State<JeoBtsApp> {
  late final AppController _controller;
  late final bool _ownsController;

  @override
  void initState() {
    super.initState();
    if (widget.controller != null) {
      _controller = widget.controller!;
      _ownsController = false;
    } else {
      _controller = AppController();
      _ownsController = true;
      unawaited(_controller.loadPrefs());
    }
  }

  @override
  void dispose() {
    if (_ownsController) {
      _controller.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: _controller,
      builder: (context, _) {
        return MaterialApp(
          title: 'JeoBts',
          debugShowCheckedModeBanner: false,
          theme: JeoBtsTheme.light(compact: _controller.compactDensity),
          darkTheme: JeoBtsTheme.dark(compact: _controller.compactDensity),
          themeMode: _controller.themeMode,
          home: HomeShell(controller: _controller),
        );
      },
    );
  }
}
