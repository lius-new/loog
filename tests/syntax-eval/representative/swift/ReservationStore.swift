import Foundation

enum ReservationError: Error, CustomStringConvertible {
    case invalidQuantity(Int)
    case insufficientStock(available: Int)
    case revisionConflict(expected: Int, actual: Int)
    case unknownReservation(UUID)

    var description: String {
        switch self {
        case let .invalidQuantity(count): return "Invalid quantity: \(count)"
        case let .insufficientStock(available): return "Only \(available) units available"
        case let .revisionConflict(expected, actual): return "Revision mismatch \(expected) != \(actual)"
        case let .unknownReservation(id): return "Unknown reservation \(id)"
        }
    }
}

struct StockKey: Hashable, Codable, Sendable {
    let depot: String
    let sku: String
}

struct Reservation: Codable, Identifiable, Sendable {
    enum Status: String, Codable, Sendable {
        case active, released, completed
    }

    let id: UUID
    let key: StockKey
    let quantity: Int
    let validUntil: Date
    var status: Status

    var expired: Bool { Date() >= validUntil }
}

protocol ReservationRepository: Sendable {
    func reserve(_ key: StockKey, quantity: Int, revision: Int?) async throws -> Reservation
    func release(id: UUID) async throws -> Reservation
}

actor ReservationStore: ReservationRepository {
    private var stock: [StockKey: Int]
    private var records: [UUID: Reservation] = [:]
    private(set) var revision = 0
    private let lease: TimeInterval = 300

    init(initialStock: [StockKey: Int]) {
        self.stock = initialStock
    }

    func reserve(_ key: StockKey, quantity: Int, revision expected: Int? = nil) throws -> Reservation {
        guard quantity > 0 else { throw ReservationError.invalidQuantity(quantity) }
        if let expected, expected != revision {
            throw ReservationError.revisionConflict(expected: expected, actual: revision)
        }
        let available = stock[key, default: 0]
        guard quantity <= available else {
            throw ReservationError.insufficientStock(available: available)
        }

        let id = UUID()
        let record = Reservation(id: id, key: key, quantity: quantity,
                                 validUntil: Date().addingTimeInterval(lease), status: .active)
        stock[key] = available - quantity
        records[id] = record
        revision += 1
        return record
    }

    func release(id: UUID) throws -> Reservation {
        guard var reservation = records[id] else { throw ReservationError.unknownReservation(id) }
        guard reservation.status == .active else { return reservation }
        stock[reservation.key, default: 0] += reservation.quantity
        reservation.status = .released
        records[id] = reservation
        revision += 1
        return reservation
    }

    func activeReservations(for depot: String) -> [Reservation] {
        records.values.filter { value in
            value.status == .active && value.key.depot == depot
        }.sorted { left, right in
            left.validUntil < right.validUntil
        }
    }

    func expire(at now: Date = Date()) throws -> [UUID] {
        let expired = records.values.filter { $0.status == .active && $0.validUntil <= now }.map(\.id)
        for id in expired { _ = try release(id: id) }
        return expired
    }

    func snapshot() -> [StockKey: Int] { stock }
}

struct BatchRequest: Sendable {
    var key: StockKey
    var quantity: Int
}

struct BatchProcessor {
    let store: any ReservationRepository

    func submit(_ requests: [BatchRequest]) async -> [Result<Reservation, Error>] {
        await withTaskGroup(of: Result<Reservation, Error>.self) { group in
            for request in requests {
                group.addTask {
                    do {
                        return .success(try await store.reserve(request.key, quantity: request.quantity, revision: nil))
                    } catch {
                        return .failure(error)
                    }
                }
            }
            var results: [Result<Reservation, Error>] = []
            for await result in group { results.append(result) }
            return results
        }
    }
}

@main
struct Demonstration {
    static func main() async throws {
        let key = StockKey(depot: "西仓", sku: "BOX-1001")
        let store = ReservationStore(initialStock: [key: 12])
        let processor = BatchProcessor(store: store)
        let records = await processor.submit([
            .init(key: key, quantity: 7), .init(key: key, quantity: 8)
        ])
        for result in records {
            switch result {
            case let .success(reservation):
                print("Accepted \(reservation.id): \(reservation.quantity) units")
            case let .failure(error):
                print("Rejected: \(error)")
            }
        }
    }
}
