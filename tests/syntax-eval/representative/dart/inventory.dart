import 'dart:async';
import 'dart:convert';

enum InventoryState { draft, available, archived }

final class Product {
  const Product({required this.id, required this.title, required this.quantity,
    this.state = InventoryState.draft});

  final String id;
  final String title;
  final int quantity;
  final InventoryState state;

  factory Product.fromJson(Map<String, Object?> json) {
    return switch (json) {
      {'id': String id, 'title': String title, 'quantity': int quantity}
          when quantity >= 0 => Product(id: id, title: title, quantity: quantity,
        state: InventoryState.available),
      _ => throw FormatException('Invalid product: $json'),
    };
  }

  Product copyWith({String? title, int? quantity, InventoryState? state}) => Product(
    id: id,
    title: title ?? this.title,
    quantity: quantity ?? this.quantity,
    state: state ?? this.state,
  );

  Map<String, Object?> toJson() => {'id': id, 'title': title,
    'quantity': quantity, 'state': state.name};

  @override
  String toString() => '$title ($id): $quantity';
}

sealed class InventoryEvent {
  const InventoryEvent(this.id);
  final String id;
}

final class ProductAdded extends InventoryEvent {
  ProductAdded(this.product) : super(product.id);
  final Product product;
}

final class QuantityChanged extends InventoryEvent {
  const QuantityChanged(super.id, this.delta);
  final int delta;
}

final class ProductArchived extends InventoryEvent {
  const ProductArchived(super.id);
}

abstract interface class InventoryRepository {
  Future<List<Product>> load();
  Future<void> save(Iterable<Product> products);
}

class MemoryRepository implements InventoryRepository {
  String _payload = '[]';

  @override
  Future<List<Product>> load() async {
    final data = jsonDecode(_payload) as List<Object?>;
    return [for (final record in data) Product.fromJson((record as Map).cast<String, Object?>())];
  }

  @override
  Future<void> save(Iterable<Product> products) async {
    _payload = jsonEncode(products.map((product) => product.toJson()).toList());
  }
}

final class Inventory {
  Inventory(this.repository);
  final InventoryRepository repository;
  final Map<String, Product> _products = {};
  final _events = StreamController<InventoryEvent>.broadcast();

  Stream<InventoryEvent> get events => _events.stream;
  Iterable<Product> get products => _products.values.where((p) => p.state != InventoryState.archived);

  Future<void> initialize() async {
    for (final product in await repository.load()) {
      _products[product.id] = product;
    }
  }

  Future<void> apply(InventoryEvent event) async {
    final existing = _products[event.id];
    _products[event.id] = switch (event) {
      ProductAdded(:final product) when existing == null => product,
      QuantityChanged(:final delta) when existing != null && existing.quantity + delta >= 0 =>
        existing.copyWith(quantity: existing.quantity + delta),
      ProductArchived() when existing != null => existing.copyWith(state: InventoryState.archived),
      _ => throw StateError('Cannot apply ${event.runtimeType} to ${event.id}'),
    };
    await repository.save(_products.values);
    _events.add(event);
  }

  Future<void> close() => _events.close();
}

extension StockReport on Iterable<Product> {
  ({int total, List<Product> lowStock}) report({int threshold = 10}) {
    var total = 0;
    final lowStock = <Product>[];
    for (final product in this) {
      total += product.quantity;
      if (product.quantity < threshold) lowStock.add(product);
    }
    lowStock.sort((a, b) => a.quantity.compareTo(b.quantity));
    return (total: total, lowStock: lowStock);
  }
}

Future<void> main() async {
  final inventory = Inventory(MemoryRepository());
  await inventory.initialize();
  final subscription = inventory.events.listen((event) => print('Updated ${event.id}'));
  try {
    await inventory.apply(ProductAdded(const Product(id: 'AX-12', title: '北区零件', quantity: 24)));
    await inventory.apply(const QuantityChanged('AX-12', -16));
    final (:total, :lowStock) = inventory.products.report();
    print('''Inventory report:
Total: $total
Low stock: ${lowStock.join(', ')}
''');
  } finally {
    await subscription.cancel();
    await inventory.close();
  }
}
