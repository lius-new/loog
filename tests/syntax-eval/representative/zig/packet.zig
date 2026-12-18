const std = @import("std");

const ParseError = error{ Truncated, InvalidKind, InvalidLength };

const Kind = enum(u8) { ping = 1, update = 2, complete = 3 };

const Header = struct {
    kind: Kind,
    flags: u8,
    length: u16,
    sequence: u32,

    pub const byte_len = 8;

    fn parse(input: []const u8) ParseError!Header {
        if (input.len < byte_len) return error.Truncated;
        const kind = std.meta.intToEnum(Kind, input[0]) catch return error.InvalidKind;
        return .{ .kind = kind, .flags = input[1],
            .length = std.mem.readInt(u16, input[2..4], .big),
            .sequence = std.mem.readInt(u32, input[4..8], .big) };
    }
};

const Packet = struct {
    header: Header,
    payload: []const u8,

    pub fn parse(input: []const u8) ParseError!Packet {
        const header = try Header.parse(input);
        const end = Header.byte_len + @as(usize, header.length);
        if (end != input.len) return error.InvalidLength;
        return .{ .header = header, .payload = input[Header.byte_len..end] };
    }
};

fn writePacket(writer: anytype, kind: Kind, sequence: u32, payload: []const u8) !void {
    var header: [Header.byte_len]u8 = undefined;
    const payload_length = std.math.cast(u16, payload.len) orelse return error.InvalidLength;
    header[0] = @intFromEnum(kind);
    header[1] = 0;
    std.mem.writeInt(u16, header[2..4], payload_length, .big);
    std.mem.writeInt(u32, header[4..8], sequence, .big);
    try writer.writeAll(&header);
    try writer.writeAll(payload);
}

fn describe(packet: Packet) void {
    std.debug.print("kind={s} sequence={d} payload={s}\n", .{
        @tagName(packet.header.kind), packet.header.sequence, packet.payload,
    });
}

pub fn main() !void {
    var storage: [256]u8 = undefined;
    var stream = std.io.fixedBufferStream(&storage);
    try writePacket(stream.writer(), .update, 23, "inventory updated");
    const packet = try Packet.parse(stream.getWritten());
    describe(packet);
}

test "invalid length is detected" {
    const bytes = [_]u8{ 1, 0, 0, 4, 0, 0, 0, 1, 0 };
    try std.testing.expectError(error.InvalidLength, Packet.parse(&bytes));
}
