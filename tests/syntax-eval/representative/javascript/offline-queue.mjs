const DEFAULTS = Object.freeze({ maxRetries: 4, baseDelay: 200, limit: 3 });
const MESSAGE = Symbol("queue-message");
const TERMINAL = new Set(["done", "cancelled", "failed"]);

export class MemoryStore {
  #records = new Map();

  async load() {
    return [...this.#records.values()].map(record => ({ ...record }));
  }

  async save(record) {
    this.#records.set(record.id, structuredClone(record));
  }

  async remove(id) {
    return this.#records.delete(id);
  }
}

export class OfflineQueue extends EventTarget {
  #jobs = new Map();
  #handlers = new Map();
  #active = new Map();
  #options;
  #store;
  #stopping = false;

  constructor(store = new MemoryStore(), options = {}) {
    super();
    this.#store = store;
    this.#options = { ...DEFAULTS, ...options };
  }

  async restore() {
    const existing = await this.#store.load();
    for (const job of existing) {
      if (job.state === "running") job.state = "ready";
      this.#jobs.set(job.id, job);
    }
    return this.#jobs.size;
  }

  register(type, handler) {
    if (this.#handlers.has(type)) throw new Error(`Duplicate handler: ${type}`);
    this.#handlers.set(type, handler);
    return () => this.#handlers.delete(type);
  }

  async enqueue(type, payload, { priority = 0, id = crypto.randomUUID() } = {}) {
    if (!this.#handlers.has(type)) throw new RangeError("Unknown job type");
    if (this.#jobs.has(id)) return this.#jobs.get(id);
    const job = {
      id, type, payload, priority,
      createdAt: Date.now(), attempts: 0,
      state: "ready", lastError: null,
      [MESSAGE]: "Queued / en attente",
    };
    this.#jobs.set(id, job);
    await this.#store.save(job);
    this.#emit("enqueued", job);
    return job;
  }

  #emit(type, detail) {
    this.dispatchEvent(new CustomEvent(type, { detail }));
  }

  get status() {
    const counts = {};
    for (const { state } of this.#jobs.values()) counts[state] = (counts[state] ?? 0) + 1;
    return Object.freeze(counts);
  }

  #next() {
    const now = Date.now();
    return [...this.#jobs.values()]
      .filter(job => job.state === "ready" && (job.retryAt ?? 0) <= now)
      .sort((a, b) => b.priority - a.priority || a.createdAt - b.createdAt)[0];
  }

  async runOnce() {
    if (this.#stopping || this.#active.size >= this.#options.limit) return false;
    const job = this.#next();
    if (!job) return false;
    const controller = new AbortController();
    this.#active.set(job.id, controller);
    const handler = this.#handlers.get(job.type);
    job.state = "running";
    job.attempts++;
    try {
      await this.#store.save(job);
      const response = await handler(job.payload, { signal: controller.signal, attempt: job.attempts });
      job.result = response?.data ?? response;
      job.state = controller.signal.aborted ? "cancelled" : "done";
      this.#emit(job.state, { id: job.id, result: job.result });
    } catch (error) {
      if (controller.signal.aborted) {
        job.state = "cancelled";
      } else if (job.attempts >= this.#options.maxRetries) {
        job.state = "failed";
      } else {
        job.state = "ready";
        job.retryAt = Date.now() + this.#options.baseDelay * 2 ** (job.attempts - 1);
      }
      job.lastError = error instanceof Error ? error.message : String(error);
      this.#emit("job-error", { job, error });
    } finally {
      this.#active.delete(job.id);
      await this.#store.save(job);
    }
    return true;
  }

  *pending() {
    for (const job of this.#jobs.values()) {
      if (!TERMINAL.has(job.state)) yield { ...job };
    }
  }

  async *watch({ interval = 50, signal } = {}) {
    while (!signal?.aborted && !this.#stopping) {
      const pending = [...this.pending()];
      yield pending;
      if (!pending.length) break;
      await new Promise(resolve => setTimeout(resolve, interval));
    }
  }

  async cancel(id) {
    this.#active.get(id)?.abort();
    const job = this.#jobs.get(id);
    if (!job || TERMINAL.has(job.state)) return false;
    job.state = "cancelled";
    await this.#store.save(job);
    return true;
  }

  stop() {
    this.#stopping = true;
    for (const controller of this.#active.values()) controller.abort();
  }
}

export function parseKey(raw) {
  const match = /^(?<group>[\p{L}\w-]+):(?<number>\d+)$/u.exec(raw.trim());
  return match?.groups ? { group: match.groups.group, number: Number(match.groups.number) } : null;
}

export async function demo() {
  const queue = new OfflineQueue();
  queue.register("sync", async ({ key }, { signal, attempt }) => {
    signal.throwIfAborted();
    return { data: `Sync ${key} (try ${attempt})` };
  });
  queue.addEventListener("done", ({ detail }) => console.info(detail));
  await queue.enqueue("sync", { key: "装置:42" }, { priority: 10 });
  await queue.runOnce();
  return queue.status;
}
