import 'dart:async';
import 'dart:convert';

typedef Message = ({String topic, Map<String, Object?> payload});
typedef MessageHandler = FutureOr<void> Function(Message message);

final class Route {
  Route(String pattern, this.handler) : pattern = RegExp(pattern);
  final RegExp pattern;
  final MessageHandler handler;

  bool matches(String topic) => pattern.hasMatch(topic);
}

class MessageRouter {
  final _routes = <Route>[];
  final StreamController<Message> _queue = StreamController<Message>();
  final StreamController<Object> _errors = StreamController<Object>.broadcast();
  StreamSubscription<Message>? _subscription;

  Stream<Object> get errors => _errors.stream;

  void on(String pattern, MessageHandler handler) {
    _routes.add(Route(pattern, handler));
  }

  void start() {
    _subscription ??= _queue.stream.asyncMap(_dispatch).listen(null, onError: _errors.add);
  }

  Future<void> _dispatch(Message message) async {
    final matching = _routes.where((route) => route.matches(message.topic));
    for (final route in matching) {
      try {
        await route.handler(message);
      } on FormatException catch (error, stack) {
        _errors.addError(error, stack);
      }
    }
  }

  void post(String source) {
    final decoded = jsonDecode(source);
    switch (decoded) {
      case {'topic': String topic, 'payload': Map<String, Object?> payload}:
        _queue.add((topic: topic, payload: payload));
      default:
        throw const FormatException('Expected topic and payload');
    }
  }

  Future<void> dispose() async {
    await _queue.close();
    await _subscription?.cancel();
    await _errors.close();
  }
}

Future<void> main() async {
  final router = MessageRouter();
  final totals = <String, int>{};
  router.on(r'^sensor/[a-z-]+$', (message) {
    if (message.payload case {'value': int value}) {
      final sensor = message.topic.split('/').last;
      totals.update(sensor, (previous) => previous + value, ifAbsent: () => value);
    }
  });
  final errors = router.errors.listen((error) => print('router error: $error'));
  router.start();
  for (final value in [11, 12, 19]) {
    router.post(jsonEncode({'topic': 'sensor/loading-bay', 'payload': {'value': value}}));
  }
  await router.dispose();
  await errors.cancel();
  print('Totals: $totals');
}
