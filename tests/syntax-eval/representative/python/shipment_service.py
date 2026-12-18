"""Plan deliveries from multiple depots and retain a small decision audit."""

from __future__ import annotations

import asyncio
import json
import logging
import re
from collections import defaultdict
from dataclasses import asdict, dataclass, field
from datetime import datetime, timedelta, timezone
from enum import StrEnum
from itertools import groupby
from pathlib import Path
from typing import AsyncIterator, Callable, Iterable, Protocol, TypeVar

LOG = logging.getLogger(__name__)
DEFAULT_TIMEOUT = timedelta(seconds=10)
SKU_PATTERN = re.compile(r"^[A-Z]{3}-\d{4}$")
T = TypeVar("T")


class State(StrEnum):
    QUEUED = "queued"
    RESERVED = "reserved"
    SHIPPED = "shipped"
    FAILED = "failed"


@dataclass(frozen=True, slots=True)
class Order:
    reference: str
    depot: str
    sku: str
    count: int
    created: datetime

    def __post_init__(self) -> None:
        if not SKU_PATTERN.fullmatch(self.sku):
            raise ValueError(f"Invalid SKU: {self.sku!r}")
        if self.count <= 0:
            raise ValueError("count must be positive")


@dataclass(slots=True)
class Decision:
    order: Order
    state: State = State.QUEUED
    reasons: list[str] = field(default_factory=list)

    def transition(self, new_state: State, reason: str) -> None:
        allowed = {
            State.QUEUED: {State.RESERVED, State.FAILED},
            State.RESERVED: {State.SHIPPED, State.FAILED},
        }
        if new_state not in allowed.get(self.state, set()):
            raise RuntimeError(f"{self.state.value} → {new_state.value} is invalid")
        self.state = new_state
        self.reasons.append(reason)


class Inventory(Protocol):
    async def reserve(self, depot: str, sku: str, count: int) -> bool: ...

    async def release(self, depot: str, sku: str, count: int) -> None: ...


class LocalInventory:
    def __init__(self, balances: dict[tuple[str, str], int]) -> None:
        self._balances = balances.copy()
        self._lock = asyncio.Lock()

    async def reserve(self, depot: str, sku: str, count: int) -> bool:
        key = (depot, sku)
        async with self._lock:
            available = self._balances.get(key, 0)
            if available < count:
                return False
            self._balances[key] = available - count
            return True

    async def release(self, depot: str, sku: str, count: int) -> None:
        async with self._lock:
            key = (depot, sku)
            self._balances[key] = self._balances.get(key, 0) + count


def group_orders(orders: Iterable[Order]) -> dict[str, list[Order]]:
    ordered = sorted(orders, key=lambda order: (order.depot, order.created))
    return {depot: list(items) for depot, items in groupby(ordered, lambda o: o.depot)}


def choose(items: Iterable[T], predicate: Callable[[T], bool]) -> T | None:
    return next((item for item in items if predicate(item)), None)


class ShipmentService:
    def __init__(self, inventory: Inventory, parallelism: int = 4) -> None:
        self.inventory = inventory
        self.semaphore = asyncio.Semaphore(parallelism)

    async def dispatch(self, order: Order) -> Decision:
        decision = Decision(order)
        async with self.semaphore:
            reserved = False
            try:
                async with asyncio.timeout(DEFAULT_TIMEOUT.total_seconds()):
                    reserved = await self.inventory.reserve(order.depot, order.sku, order.count)
                    if not reserved:
                        decision.transition(State.FAILED, "not enough stock")
                        return decision
                    decision.transition(State.RESERVED, "inventory locked")
                    await asyncio.sleep(0)
                    decision.transition(State.SHIPPED, "manifest created")
            except (TimeoutError, RuntimeError) as exc:
                if reserved:
                    await self.inventory.release(order.depot, order.sku, order.count)
                if decision.state in {State.QUEUED, State.RESERVED}:
                    decision.transition(State.FAILED, str(exc))
                LOG.warning("could not send %s: %s", order.reference, exc)
        return decision

    async def run(self, orders: Iterable[Order]) -> AsyncIterator[Decision]:
        active: set[asyncio.Task[Decision]] = set()
        async with asyncio.TaskGroup() as tasks:
            for depot, batch in group_orders(orders).items():
                LOG.info("dispatching %s orders from %s", len(batch), depot)
                for order in batch:
                    active.add(tasks.create_task(self.dispatch(order)))
            for result in asyncio.as_completed(active):
                yield await result


def render_report(decisions: Iterable[Decision]) -> str:
    counts: dict[str, int] = defaultdict(int)
    details: list[dict[str, object]] = []
    for decision in decisions:
        counts[decision.state.value] += 1
        details.append({"reference": decision.order.reference, "state": decision.state.value,
                        "history": decision.reasons})
    return json.dumps({"counts": counts, "details": details}, ensure_ascii=False, indent=2)


def load_orders(path: Path) -> list[Order]:
    """Read a UTF-8 manifest where timestamps use the RFC3339 representation."""
    with path.open(encoding="utf-8") as stream:
        rows = json.load(stream)
    result = []
    for row in rows:
        match row:
            case {"reference": ref, "depot": depot, "sku": sku, "count": count, "created": stamp}:
                result.append(Order(ref, depot, sku, int(count), datetime.fromisoformat(stamp)))
            case _:
                LOG.error("Ignoring malformed manifest entry %r", row)
    return result


async def main() -> None:
    timestamp = datetime.now(timezone.utc)
    depot = LocalInventory({("西仓", "BOX-1001"): 12})
    service = ShipmentService(depot)
    sample = [Order("REF-A", "西仓", "BOX-1001", 8, timestamp),
              Order("REF-B", "西仓", "BOX-1001", 6, timestamp + timedelta(seconds=1))]
    results = [result async for result in service.run(sample)]
    print(render_report(results))


if __name__ == "__main__":
    logging.basicConfig(level=logging.INFO)
    asyncio.run(main())
