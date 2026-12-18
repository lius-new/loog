using System;
using System.Collections.Generic;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;

namespace Warehouse.Orders;

public enum OrderStatus { Pending, Reserved, Shipped, Cancelled }

public readonly record struct ProductId(string Value);

public sealed record LineItem(ProductId Product, int Quantity, decimal UnitPrice)
{
    public decimal Total => Quantity * UnitPrice;
}

public sealed class Order
{
    private readonly List<LineItem> items = new();

    public Order(Guid id) => Id = id;
    public Guid Id { get; }
    public OrderStatus Status { get; private set; } = OrderStatus.Pending;
    public IReadOnlyList<LineItem> Items => items;
    public decimal Subtotal => items.Sum(item => item.Total);

    public void Add(LineItem item)
    {
        if (Status != OrderStatus.Pending)
            throw new InvalidOperationException("The order is already finalized.");

        if (item is not { Quantity: > 0, UnitPrice: >= 0 })
            throw new ArgumentOutOfRangeException(nameof(item));

        items.Add(item);
    }

    internal void Transition(OrderStatus next) => Status = (Status, next) switch
    {
        (OrderStatus.Pending, OrderStatus.Reserved) => next,
        (OrderStatus.Reserved, OrderStatus.Shipped) => next,
        (OrderStatus.Pending or OrderStatus.Reserved, OrderStatus.Cancelled) => next,
        _ => throw new InvalidOperationException($"Cannot transition {Status} to {next}")
    };
}

public interface IWarehouse
{
    ValueTask<bool> ReserveAsync(ProductId product, int quantity, CancellationToken cancellationToken);
    ValueTask ReleaseAsync(ProductId product, int quantity, CancellationToken cancellationToken);
}

public sealed record ReservationResult(bool Success, IReadOnlyList<string> Messages);

public sealed class OrderProcessor(IWarehouse warehouse, Action<string> log)
{
    private const int MaxAttempts = 3;

    public event EventHandler<Order>? Reserved;

    public async Task<ReservationResult> ReserveAsync(Order order, CancellationToken cancellationToken = default)
    {
        if (order.Items.Count == 0)
            return new ReservationResult(false, new[] { "No order lines." });

        List<LineItem> reservedItems = new();
        List<string> messages = new();
        try
        {
            foreach (var group in order.Items.GroupBy(item => item.Product))
            {
                int quantity = group.Sum(item => item.Quantity);
                if (!await TryReserveAsync(group.Key, quantity, cancellationToken))
                {
                    messages.Add($"Insufficient stock for {group.Key.Value}.");
                    await RollbackAsync(reservedItems, CancellationToken.None);
                    return new ReservationResult(false, messages);
                }

                reservedItems.Add(new LineItem(group.Key, quantity, 0));
            }
        }
        catch
        {
            await RollbackAsync(reservedItems, CancellationToken.None);
            throw;
        }

        order.Transition(OrderStatus.Reserved);
        Reserved?.Invoke(this, order);
        log($"Reserved order {order.Id:N}, subtotal {order.Subtotal:C}");
        return new ReservationResult(true, messages);
    }

    private async ValueTask<bool> TryReserveAsync(ProductId product, int quantity, CancellationToken token)
    {
        for (var attempt = 1; attempt <= MaxAttempts; attempt++)
        {
            token.ThrowIfCancellationRequested();
            if (await warehouse.ReserveAsync(product, quantity, token)) return true;
            if (attempt < MaxAttempts) await Task.Delay(TimeSpan.FromMilliseconds(20 * attempt), token);
        }
        return false;
    }

    private async Task RollbackAsync(IEnumerable<LineItem> items, CancellationToken token)
    {
        foreach (var item in items.Reverse())
            await warehouse.ReleaseAsync(item.Product, item.Quantity, token);
    }
}

public sealed class MemoryWarehouse : IWarehouse
{
    private readonly Dictionary<ProductId, int> stock = new();
    private readonly object gate = new();

    public void SetStock(ProductId product, int quantity)
    {
        lock (gate) stock[product] = quantity;
    }

    public ValueTask<bool> ReserveAsync(ProductId product, int quantity, CancellationToken token)
    {
        token.ThrowIfCancellationRequested();
        lock (gate)
        {
            if (!stock.TryGetValue(product, out var current) || current < quantity)
                return ValueTask.FromResult(false);
            stock[product] = current - quantity;
            return ValueTask.FromResult(true);
        }
    }

    public ValueTask ReleaseAsync(ProductId product, int quantity, CancellationToken token)
    {
        lock (gate) stock[product] = stock.GetValueOrDefault(product) + quantity;
        return ValueTask.CompletedTask;
    }
}
