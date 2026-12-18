package fixture.shipping

import java.time.Clock
import java.time.Instant
import java.time.Duration
import java.util.UUID
import kotlin.math.min

@JvmInline
value class ShipmentId(val value: UUID) {
    companion object {
        fun create(): ShipmentId = ShipmentId(UUID.randomUUID())
    }
}

data class Item(val sku: String, val count: Int, val kilograms: Double) {
    init {
        require(sku.isNotBlank()) { "invalid SKU" }
        require(count > 0 && kilograms >= 0)
    }
    val totalWeight: Double get() = count * kilograms
}

data class Shipment(
    val id: ShipmentId,
    val destination: String,
    val items: List<Item>,
    val createdAt: Instant,
)

sealed interface PlanResult<out T> {
    data class Accepted<T>(val value: T) : PlanResult<T>
    data class Rejected(val reason: String, val code: Int = 422) : PlanResult<Nothing>
}

inline fun <T, R> PlanResult<T>.map(transform: (T) -> R): PlanResult<R> =
    when (this) {
        is PlanResult.Accepted -> PlanResult.Accepted(transform(value))
        is PlanResult.Rejected -> this
    }

interface RateProvider {
    fun quote(destination: String, weight: Double): Double?
}

class FlatRates(private val zones: Map<String, Double>) : RateProvider {
    override fun quote(destination: String, weight: Double): Double? =
        zones[destination]?.let { rate -> rate + weight * 1.75 }
}

class ShipmentPlanner(
    private val rates: RateProvider,
    private val clock: Clock = Clock.systemUTC(),
    private val maximumWeight: Double = 25.0,
) {
    private val pending = mutableMapOf<ShipmentId, Shipment>()

    fun submit(destination: String, items: Collection<Item>): PlanResult<Shipment> {
        if (destination.isBlank() || items.isEmpty()) {
            return PlanResult.Rejected("Incomplete shipment")
        }
        val normalized = items.groupBy { it.sku }
            .map { (sku, group) -> Item(sku, group.sumOf { it.count }, group.first().kilograms) }
        val weight = normalized.sumOf(Item::totalWeight)
        if (weight > maximumWeight) {
            return PlanResult.Rejected("Weight exceeds ${maximumWeight}kg")
        }
        if (rates.quote(destination, weight) == null) {
            return PlanResult.Rejected("No carrier accepts $destination", 404)
        }
        val shipment = Shipment(ShipmentId.create(), destination, normalized, clock.instant())
        pending[shipment.id] = shipment
        return PlanResult.Accepted(shipment)
    }

    fun quote(id: ShipmentId): Double? = pending[id]?.let {
        rates.quote(it.destination, it.items.sumOf(Item::totalWeight))
    }

    fun next(maximum: Int = 10): List<Shipment> =
        pending.values.sortedBy(Shipment::createdAt).take(min(pending.size, maximum))

    fun expire(age: Duration): List<ShipmentId> {
        val threshold = clock.instant().minus(age)
        val ids = pending.values.filter { it.createdAt.isBefore(threshold) }.map(Shipment::id)
        ids.forEach(pending::remove)
        return ids
    }

    fun manifest(id: ShipmentId): String = pending[id]?.run {
        """
        Shipment: ${id.value}
        Destination: $destination / 配送先
        Total: ${items.sumOf(Item::count)} units
        Weight: ${items.sumOf(Item::totalWeight)} kg
        """.trimIndent()
    } ?: "Shipment unavailable"
}

fun main() {
    val planner = ShipmentPlanner(FlatRates(mapOf("Nord" to 5.0, "Sud" to 8.0)))
    when (val result = planner.submit("Nord", listOf(Item("fixture-k1", 2, 0.8)))) {
        is PlanResult.Accepted -> {
            println(planner.manifest(result.value.id))
            println("Estimated cost: ${planner.quote(result.value.id)}")
        }
        is PlanResult.Rejected -> println("Rejected: ${result.reason}")
    }
}
