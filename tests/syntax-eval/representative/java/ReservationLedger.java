package fixture.reservations;

import java.io.*;
import java.time.*;
import java.time.format.DateTimeFormatter;
import java.util.*;
import java.util.concurrent.ConcurrentHashMap;
import java.util.function.Predicate;
import java.util.stream.Collectors;

public final class ReservationLedger {
    public enum State { PENDING, CONFIRMED, EXPIRED, CANCELLED }

    public record BookingId(UUID value) {
        public BookingId {
            Objects.requireNonNull(value, "booking id");
        }
        public static BookingId create() {
            return new BookingId(UUID.randomUUID());
        }
    }

    public record Booking(
            BookingId id, String customer, Instant createdAt,
            Duration hold, List<String> items, State state) {
        public Booking {
            Objects.requireNonNull(id);
            Objects.requireNonNull(customer);
            Objects.requireNonNull(createdAt);
            Objects.requireNonNull(hold);
            items = List.copyOf(items);
            if (customer.isBlank() || items.isEmpty() || hold.isNegative()) {
                throw new IllegalArgumentException("incomplete reservation");
            }
        }

        boolean isExpiredAt(Instant now) {
            return state == State.PENDING && !now.isBefore(createdAt.plus(hold));
        }

        Booking transition(State next) {
            return new Booking(id, customer, createdAt, hold, items, next);
        }
    }

    public sealed interface Outcome<T> permits Success, Failure {
        Optional<T> value();
    }

    public record Success<T>(T result) implements Outcome<T> {
        @Override public Optional<T> value() { return Optional.of(result); }
    }

    public record Failure<T>(String message) implements Outcome<T> {
        @Override public Optional<T> value() { return Optional.empty(); }
    }

    private final Clock clock;
    private final Map<BookingId, Booking> bookings = new ConcurrentHashMap<>();

    public ReservationLedger(Clock clock) {
        this.clock = Objects.requireNonNull(clock);
    }

    public Booking reserve(String customer, Collection<String> items) {
        var id = BookingId.create();
        var booking = new Booking(id, customer, clock.instant(),
                Duration.ofMinutes(12), new ArrayList<>(items), State.PENDING);
        if (bookings.putIfAbsent(id, booking) != null) {
            throw new IllegalStateException("unexpected ID collision");
        }
        return booking;
    }

    public Outcome<Booking> confirm(BookingId id) {
        var changed = bookings.computeIfPresent(id, (key, old) -> {
            if (old.isExpiredAt(clock.instant())) return old.transition(State.EXPIRED);
            return old.state() == State.PENDING ? old.transition(State.CONFIRMED) : old;
        });
        if (changed == null) return new Failure<>("unknown reservation");
        return switch (changed.state()) {
            case CONFIRMED -> new Success<>(changed);
            case EXPIRED -> new Failure<>("reservation has expired");
            default -> new Failure<>("cannot confirm in state " + changed.state());
        };
    }

    public boolean cancel(BookingId id) {
        var cancelled = bookings.computeIfPresent(id, (key, old) ->
                old.state() == State.EXPIRED ? old : old.transition(State.CANCELLED));
        return cancelled != null && cancelled.state() == State.CANCELLED;
    }

    public long expirePending() {
        Instant now = clock.instant();
        return bookings.keySet().stream().filter(id -> {
            var previous = bookings.get(id);
            var current = bookings.computeIfPresent(id, (key, old) ->
                    old.isExpiredAt(now) ? old.transition(State.EXPIRED) : old);
            return previous != null && current != null
                    && previous.state() != current.state() && current.state() == State.EXPIRED;
        }).count();
    }

    public List<Booking> search(Predicate<? super Booking> predicate) {
        return bookings.values().stream().filter(predicate)
                .sorted(Comparator.comparing(Booking::createdAt)
                        .thenComparing(booking -> booking.id().value()))
                .toList();
    }

    public Map<State, Long> countByState() {
        return Collections.unmodifiableMap(search(booking -> true).stream().collect(
                Collectors.groupingBy(Booking::state, () -> new EnumMap<>(State.class), Collectors.counting())));
    }

    public static String describe(Outcome<?> outcome) {
        if (outcome instanceof Success<?> success) return "Accepted: " + success.result();
        if (outcome instanceof Failure<?> failure) return "Rejected: " + failure.message();
        throw new AssertionError("unexpected outcome");
    }

    private static String csv(String input) {
        return "\"" + input.replace("\"", "\"\"") + "\"";
    }

    public void exportCsv(Writer destination) throws IOException {
        try (var writer = new BufferedWriter(destination)) {
            writer.write("id,customer,status,createdAt,items\n");
            for (Booking booking : search(entry -> true)) {
                writer.write(String.join(",",
                        csv(booking.id().value().toString()), csv(booking.customer()),
                        csv(booking.state().name()),
                        csv(DateTimeFormatter.ISO_INSTANT.format(booking.createdAt())),
                        csv(String.join("|", booking.items()))));
                writer.newLine();
            }
        }
    }

    private static final String USAGE = """
        Reservations — Réservations
        A booking is accepted only while the hold is active.
        The ledger transitions a record atomically.
        """;

    public static void main(String[] args) throws IOException {
        var ledger = new ReservationLedger(Clock.systemUTC());
        var first = ledger.reserve("Ari 山田", List.of("sensor-1", "case"));
        var second = ledger.reserve("Šimon", List.of("sensor-2"));
        System.out.println(USAGE);
        System.out.println(describe(ledger.confirm(first.id())));
        ledger.cancel(second.id());
        var report = new StringWriter();
        ledger.exportCsv(report);
        System.out.println(report);
    }
}
