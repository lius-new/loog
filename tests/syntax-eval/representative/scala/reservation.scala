package demo.inventory

import java.time.{Duration, Instant}
import scala.collection.mutable
import scala.concurrent.{ExecutionContext, Future}
import scala.util.{Failure, Success, Try}

object ReservationDomain:
  case class StockKey(depot: String, sku: String)
  case class Request(id: String, key: StockKey, amount: Int, expected: Option[Long] = None)
  case class Reservation(id: Long, key: StockKey, amount: Int, expiresAt: Instant)

  enum Rejection:
    case InvalidInput(message: String)
    case Insufficient(available: Int)
    case ConflictingRevision(actual: Long)

  enum Outcome:
    case Accepted(reservation: Reservation)
    case Rejected(reason: Rejection)

  trait Clock:
    def instant(): Instant

  object SystemClock extends Clock:
    def instant(): Instant = Instant.now()

  trait Inventory:
    def reserve(request: Request): Outcome
    def release(id: Long): Boolean

  class MemoryInventory(initial: Map[StockKey, Int], clock: Clock = SystemClock) extends Inventory:
    private val stock = mutable.Map.from(initial)
    private val reservations = mutable.Map.empty[Long, Reservation]
    private var revision = 0L

    def snapshot: (Long, Map[StockKey, Int]) = synchronized {
      (revision, stock.toMap)
    }

    override def reserve(request: Request): Outcome = synchronized {
      import Outcome.*
      import Rejection.*
      request match
        case Request(_, _, amount, _) if amount <= 0 =>
          Rejected(InvalidInput("Amount must be positive"))
        case Request(_, _, _, Some(expected)) if expected != revision =>
          Rejected(ConflictingRevision(revision))
        case Request(_, key, amount, _) =>
          val available = stock.getOrElse(key, 0)
          if available < amount then Rejected(Insufficient(available))
          else
            revision += 1
            stock.update(key, available - amount)
            val reservation = Reservation(revision, key, amount, clock.instant().plusSeconds(300))
            reservations.put(reservation.id, reservation)
            Accepted(reservation)
    }

    override def release(id: Long): Boolean = synchronized {
      reservations.remove(id) match
        case Some(reservation) =>
          stock.updateWith(reservation.key)(amount => Some(amount.getOrElse(0) + reservation.amount))
          revision += 1
          true
        case None => false
    }

    def removeExpired(): List[Long] = synchronized {
      val now = clock.instant()
      val ids = reservations.valuesIterator.filter(reservation => !reservation.expiresAt.isAfter(now)).map(_.id).toList
      ids.filter(release)
    }

  object Report:
    extension (outcome: Outcome)
      def label: String = outcome match
        case Outcome.Accepted(value) => s"Accepted ${value.amount} (${value.id})"
        case Outcome.Rejected(Rejection.InvalidInput(message)) => s"Invalid: $message"
        case Outcome.Rejected(Rejection.Insufficient(available)) => s"Available: $available"
        case Outcome.Rejected(Rejection.ConflictingRevision(actual)) => s"Conflict: $actual"

    def make(entries: Seq[Outcome]): Map[String, Int] = entries.groupMapReduce {
      case Outcome.Accepted(_) => "accepted"
      case Outcome.Rejected(_) => "rejected"
    }(_ => 1)(_ + _)

  class BatchService(inventory: Inventory)(using ExecutionContext):
    def submit(requests: Seq[Request]): Future[Seq[Outcome]] =
      Future.traverse(requests)(request => Future(inventory.reserve(request)))

    def releaseAll(ids: Seq[Long]): Future[Int] =
      Future.traverse(ids)(id => Future(inventory.release(id))).map(_.count(identity))

  given Ordering[StockKey] with
    def compare(a: StockKey, b: StockKey): Int =
      Ordering.Tuple2[String, String].compare((a.depot, a.sku), (b.depot, b.sku))

@main def demonstrateInventory(): Unit =
  import ReservationDomain.*
  import Report.*
  import scala.concurrent.ExecutionContext.Implicits.global
  import scala.concurrent.Await
  import scala.concurrent.duration.*

  val key = StockKey("北仓", "BOX-1001")
  val inventory = MemoryInventory(Map(key -> 12))
  val batch = BatchService(inventory)
  val requests = Seq(Request("A", key, 5), Request("B", key, 8))
  val result = Await.result(batch.submit(requests), 5.seconds)
  result.foreach(outcome => println(outcome.label))
  println(Report.make(result))
