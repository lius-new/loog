const std = @import("std");

const Allocator = std.mem.Allocator;
const Revision = u64;
const default_quantity: u32 = 0;

const ReserveError = error{ UnknownItem, InvalidQuantity, InsufficientStock, Conflict, OutOfMemory };

const Item = struct {
    sku: []const u8,
    available: u32,
    reserved: u32 = 0,

    fn total(self: Item) u32 {
        return self.available + self.reserved;
    }
};

const Reservation = struct {
    id: Revision,
    sku: []const u8,
    quantity: u32,
    status: enum { active, released, completed } = .active,
};

const Event = union(enum) {
    accepted: Reservation,
    rejected: struct { reason: ReserveError, sku: []const u8 },
};

const Ledger = struct {
    allocator: Allocator,
    stock: std.StringHashMap(Item),
    reservations: std.AutoHashMap(Revision, Reservation),
    revision: Revision = 0,

    pub fn init(allocator: Allocator) Ledger {
        return .{ .allocator = allocator, .stock = std.StringHashMap(Item).init(allocator),
            .reservations = std.AutoHashMap(Revision, Reservation).init(allocator) };
    }

    pub fn deinit(self: *Ledger) void {
        var iterator = self.stock.keyIterator();
        while (iterator.next()) |key| self.allocator.free(key.*);
        self.reservations.deinit();
        self.stock.deinit();
        self.* = undefined;
    }

    pub fn add(self: *Ledger, sku: []const u8, quantity: u32) !void {
        if (self.stock.getPtr(sku)) |existing| {
            existing.available += quantity;
            return;
        }
        const owned_key = try self.allocator.dupe(u8, sku);
        errdefer self.allocator.free(owned_key);
        try self.stock.put(owned_key, .{ .sku = owned_key, .available = quantity });
    }

    pub fn reserve(self: *Ledger, sku: []const u8, quantity: u32, expected: ?Revision) ReserveError!Reservation {
        if (quantity == 0) return error.InvalidQuantity;
        if (expected) |revision| {
            if (revision != self.revision) return error.Conflict;
        }
        const item = self.stock.getPtr(sku) orelse return error.UnknownItem;
        if (quantity > item.available) return error.InsufficientStock;
        const id = self.revision + 1;
        const reservation: Reservation = .{ .id = id, .sku = item.sku, .quantity = quantity };
        try self.reservations.put(id, reservation);
        item.available -= quantity;
        item.reserved += quantity;
        self.revision = id;
        return reservation;
    }

    pub fn release(self: *Ledger, id: Revision) bool {
        const reservation = self.reservations.getPtr(id) orelse return false;
        if (reservation.status != .active) return false;
        const item = self.stock.getPtr(reservation.sku) orelse return false;
        item.available += reservation.quantity;
        item.reserved -= reservation.quantity;
        reservation.status = .released;
        self.revision += 1;
        return true;
    }

    pub fn available(self: *const Ledger, sku: []const u8) u32 {
        return if (self.stock.get(sku)) |item| item.available else default_quantity;
    }
};

fn submit(ledger: *Ledger, sku: []const u8, quantity: u32) Event {
    return if (ledger.reserve(sku, quantity, null)) |result|
        .{ .accepted = result }
    else |err|
        .{ .rejected = .{ .reason = err, .sku = sku } };
}

fn printEvent(event: Event) void {
    switch (event) {
        .accepted => |value| std.debug.print("Accepted #{d}: {s} × {d}\n", .{ value.id, value.sku, value.quantity }),
        .rejected => |reason| std.debug.print("Rejected {s}: {s}\n", .{ reason.sku, @errorName(reason.reason) }),
    }
}

pub fn main() !void {
    var ledger = Ledger.init(std.heap.page_allocator);
    defer ledger.deinit();
    try ledger.add("BOX-1001", 12);
    const request = submit(&ledger, "BOX-1001", 8);
    printEvent(request);
    printEvent(submit(&ledger, "BOX-1001", 5));
    if (request == .accepted) _ = ledger.release(request.accepted.id);
    std.debug.print("Available: {d}\n", .{ ledger.available("BOX-1001") });
}

test "release restores stock" {
    var ledger = Ledger.init(std.testing.allocator);
    defer ledger.deinit();
    try ledger.add("BAG-1002", 8);
    const reservation = try ledger.reserve("BAG-1002", 3, null);
    try std.testing.expectEqual(@as(u32, 5), ledger.available("BAG-1002"));
    try std.testing.expect(ledger.release(reservation.id));
    try std.testing.expectEqual(@as(u32, 8), ledger.available("BAG-1002"));
}
