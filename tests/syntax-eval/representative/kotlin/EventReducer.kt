package fixture.sync

import java.time.Instant

sealed class Event(open val time: Instant) {
    data class Started(val id: String, override val time: Instant) : Event(time)
    data class Updated(val id: String, val bytes: Long, override val time: Instant) : Event(time)
    data class Finished(val id: String, override val time: Instant) : Event(time)
    data class Failed(val id: String, val message: String, override val time: Instant) : Event(time)
}

data class Transfer(
    val id: String,
    val bytes: Long = 0,
    val startedAt: Instant,
    val finished: Boolean = false,
    val error: String? = null,
)

data class ClientState(val active: Map<String, Transfer> = emptyMap()) {
    fun get(id: String): Transfer? = active[id]
    fun update(id: String, operation: (Transfer) -> Transfer): ClientState {
        val value = active[id] ?: return this
        return copy(active = active + (id to operation(value)))
    }
}

object Reducer {
    fun apply(state: ClientState, event: Event): ClientState = when (event) {
        is Event.Started -> if (state.get(event.id) == null) {
            state.copy(active = state.active + (event.id to Transfer(event.id, startedAt = event.time)))
        } else state
        is Event.Updated -> state.update(event.id) { transfer ->
            if (transfer.finished) transfer else transfer.copy(bytes = transfer.bytes + event.bytes)
        }
        is Event.Finished -> state.update(event.id) { transfer -> transfer.copy(finished = true) }
        is Event.Failed -> state.update(event.id) { transfer -> transfer.copy(finished = true, error = event.message) }
    }

    fun replay(events: Sequence<Event>): ClientState =
        events.fold(ClientState(), ::apply)
}

fun List<Transfer>.report(): String = joinToString(separator = "\n") { transfer ->
    val result = when {
        transfer.error != null -> "error: ${transfer.error}"
        transfer.finished -> "complete"
        else -> "pending"
    }
    "${transfer.id}: ${transfer.bytes} bytes ($result)"
}

fun main() {
    val now = Instant.parse("2025-03-01T12:00:00Z")
    val history = sequenceOf(
        Event.Started("north", now),
        Event.Started("西", now),
        Event.Updated("north", 1024, now.plusSeconds(1)),
        Event.Failed("西", "connection lost", now.plusSeconds(2)),
        Event.Finished("north", now.plusSeconds(3)),
    )
    val state = Reducer.replay(history)
    val (finished, pending) = state.active.values.partition { it.finished }
    println(finished.report())
    println("Still pending: ${pending.size}")
}
