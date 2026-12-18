<?php
declare(strict_types=1);

namespace Fixture\Orders;

use DateTimeImmutable;
use RuntimeException;
use InvalidArgumentException;
use JsonSerializable;

#[\Attribute(\Attribute::TARGET_METHOD)]
final class Audited
{
    public function __construct(public readonly string $event) {}
}

enum OrderStatus: string
{
    case Draft = 'draft';
    case Reserved = 'reserved';
    case Dispatched = 'dispatched';
    case Rejected = 'rejected';
}

final readonly class LineItem implements JsonSerializable
{
    public function __construct(
        public string $sku,
        public int $quantity,
        public int $unitPriceInCents,
    ) {
        if ($quantity <= 0 || $unitPriceInCents < 0) {
            throw new InvalidArgumentException('Invalid order item');
        }
    }

    public function subtotal(): int
    {
        return $this->unitPriceInCents * $this->quantity;
    }

    public function jsonSerialize(): array
    {
        return ['sku' => $this->sku, 'quantity' => $this->quantity, 'subtotal' => $this->subtotal()];
    }
}

final class Order implements JsonSerializable
{
    /** @param list<LineItem> $items */
    public function __construct(
        public readonly string $id,
        private array $items,
        private OrderStatus $status = OrderStatus::Draft,
        private ?DateTimeImmutable $dispatchedAt = null,
    ) {}

    public function total(): int
    {
        return array_sum(array_map(static fn(LineItem $item): int => $item->subtotal(), $this->items));
    }

    public function status(): OrderStatus { return $this->status; }

    public function transition(OrderStatus $next): void
    {
        $allowed = match ($this->status) {
            OrderStatus::Draft => [OrderStatus::Reserved, OrderStatus::Rejected],
            OrderStatus::Reserved => [OrderStatus::Dispatched, OrderStatus::Rejected],
            default => [],
        };
        if (!in_array($next, $allowed, true)) {
            throw new RuntimeException("Invalid state: {$this->status->value} → {$next->value}");
        }
        $this->status = $next;
        if ($next === OrderStatus::Dispatched) {
            $this->dispatchedAt = new DateTimeImmutable();
        }
    }

    public function jsonSerialize(): array
    {
        return [
            'order' => $this->id,
            'status' => $this->status->value,
            'items' => $this->items,
            'totalCents' => $this->total(),
            'dispatchedAt' => $this->dispatchedAt?->format(DATE_ATOM),
        ];
    }
}

interface Orders
{
    public function find(string $id): ?Order;
    public function save(Order $order): void;
}

trait AuditTrail
{
    /** @var list<array<string, mixed>> */
    private array $events = [];
    private function audit(string $event, array $data = []): void
    {
        $this->events[] = ['event' => $event, 'time' => new DateTimeImmutable(), ...$data];
    }
    public function events(): array { return $this->events; }
}

final class OrderService
{
    use AuditTrail;

    public function __construct(private readonly Orders $orders) {}

    #[Audited('order.dispatched')]
    public function dispatch(string $id): Order|string
    {
        $order = $this->orders->find($id);
        if ($order === null) {
            return "Unknown order: $id";
        }
        try {
            $order->transition(OrderStatus::Dispatched);
            $this->orders->save($order);
            $this->audit('order.dispatched', ['id' => $id]);
            return $order;
        } catch (RuntimeException $error) {
            $this->audit('order.failed', ['reason' => $error->getMessage()]);
            return $error->getMessage();
        }
    }
}

final class MemoryOrders implements Orders
{
    /** @var array<string, Order> */
    private array $items = [];

    public function find(string $id): ?Order { return $this->items[$id] ?? null; }
    public function save(Order $order): void { $this->items[$order->id] = $order; }
}

function fixture(): string
{
    $repository = new MemoryOrders();
    $order = new Order('DEMO-42', [new LineItem('kit-青', 2, 1299)]);
    $order->transition(OrderStatus::Reserved);
    $repository->save($order);
    $service = new OrderService($repository);
    $result = $service->dispatch($order->id);
    return json_encode($result, JSON_PRETTY_PRINT | JSON_THROW_ON_ERROR);
}
