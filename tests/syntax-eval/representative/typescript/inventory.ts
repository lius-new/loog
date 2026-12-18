type Depot = 'north' | 'west' | 'south';
type ItemId = `item-${string}`;
type Revision = number & { readonly __revision: unique symbol };

interface InventoryItem {
  readonly id: ItemId;
  sku: string;
  depot: Depot;
  available: number;
  reserved: number;
  metadata?: { tags?: readonly string[]; label?: string };
}

interface ChangeSet<T> {
  readonly revision: Revision;
  readonly values: readonly T[];
}

type Outcome<T> =
  | { kind: 'accepted'; value: T }
  | { kind: 'rejected'; message: string; code: number };

type Patch<T> = Partial<Omit<T, 'id'>>;
type StockUpdate = Patch<InventoryItem> & { id: ItemId; expected: Revision };

const depots = ['north', 'west', 'south'] as const satisfies readonly Depot[];
const SKU_PATTERN = /^[A-Z]{3}-\d{4}$/;

function asRevision(value: number): Revision { return value as Revision; }

function validCount(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 0;
}

class InventoryStore {
  readonly #items = new Map<ItemId, InventoryItem>();
  #revision = asRevision(0);

  constructor(entries: readonly InventoryItem[] = []) {
    for (const item of entries) {
      if (this.#items.has(item.id)) throw new Error(`Duplicate id ${item.id}`);
      this.#items.set(item.id, this.validate(item));
    }
  }

  get revision(): Revision { return this.#revision; }

  private validate(value: InventoryItem): InventoryItem {
    if (!SKU_PATTERN.test(value.sku)) throw new TypeError('Invalid SKU');
    if (!depots.includes(value.depot)) throw new TypeError('Unknown depot');
    if (!validCount(value.available) || !validCount(value.reserved)) throw new RangeError('Invalid quantity');
    return structuredClone(value);
  }

  snapshot(): ChangeSet<InventoryItem> {
    return Object.freeze({ revision: this.#revision, values: [...this.#items.values()].map(item => structuredClone(item)) });
  }

  apply(update: StockUpdate): Outcome<InventoryItem> {
    const existing = this.#items.get(update.id);
    if (!existing) return { kind: 'rejected', code: 404, message: 'Unknown item' };
    if (update.expected !== this.#revision) {
      return { kind: 'rejected', code: 409, message: `Expected ${update.expected}, got ${this.#revision}` };
    }
    const { id, expected, ...patch } = update;
    try {
      const next = this.validate({ ...existing, ...patch, id });
      this.#items.set(id, next);
      this.#revision = asRevision(this.#revision + 1);
      return { kind: 'accepted', value: structuredClone(next) };
    } catch (cause: unknown) {
      return { kind: 'rejected', code: 422, message: cause instanceof Error ? cause.message : 'Invalid update' };
    }
  }

  query<T>(predicate: (item: InventoryItem) => boolean, project: (item: InventoryItem) => T): T[] {
    return Array.from(this.#items.values()).filter(predicate).map(project);
  }
}

interface Subscriber<T> { (message: T): void | Promise<void>; }

class EventBus<T extends { type: string }> {
  private subscriptions = new Set<Subscriber<T>>();

  subscribe(subscriber: Subscriber<T>): () => void {
    this.subscriptions.add(subscriber);
    return () => { this.subscriptions.delete(subscriber); };
  }

  async publish(message: T): Promise<void> {
    await Promise.all([...this.subscriptions].map(async subscriber => subscriber(message)));
  }
}

type InventoryEvent = { type: 'changed'; item: InventoryItem } | { type: 'rejected'; errors: readonly string[] };

async function main(): Promise<void> {
  const store = new InventoryStore([{
    id: 'item-demo', sku: 'BOX-1001', available: 20, depot: 'north', reserved: 1,
    metadata: { tags: ['packaging'], label: '纸箱' }
  }]);
  const events = new EventBus<InventoryEvent>();
  const unsubscribe = events.subscribe(event => {
    if (event.type === 'changed') console.log(event.item.metadata?.label ?? event.item.sku);
    else console.warn(event.errors.join('; '));
  });
  const update = store.apply({ id: 'item-demo', expected: store.revision, available: 17 });
  switch (update.kind) {
    case 'accepted': await events.publish({ type: 'changed', item: update.value }); break;
    case 'rejected': await events.publish({ type: 'rejected', errors: [update.message] }); break;
    default: ((impossible: never) => impossible)(update);
  }
  unsubscribe();
}

void main();
