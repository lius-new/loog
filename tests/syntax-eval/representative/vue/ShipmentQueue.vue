<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';

type State = 'pending' | 'accepted' | 'failed';
interface Shipment {
  id: string;
  destination: string;
  count: number;
  state: State;
  updatedAt: string;
}

const props = defineProps<{
  initial: Shipment[];
  load: () => Promise<Shipment[]>;
}>();
const emit = defineEmits<{
  (event: 'open', id: string): void;
  (event: 'refresh', entries: Shipment[]): void;
}>();

const entries = ref<Shipment[]>([...props.initial]);
const stateFilter = ref<State | 'all'>('all');
const query = ref('');
const loading = ref(false);
const failure = ref<string | null>(null);
const selectedId = ref<string | null>(null);
let timer: ReturnType<typeof setInterval> | undefined;

const filtered = computed(() => entries.value
  .filter(row => stateFilter.value === 'all' || row.state === stateFilter.value)
  .filter(row => `${row.id} ${row.destination}`.toLowerCase().includes(query.value.trim().toLowerCase()))
  .sort((a, b) => b.updatedAt.localeCompare(a.updatedAt)));

const grouped = computed(() => filtered.value.reduce<Record<string, Shipment[]>>((groups, entry) => {
  const key = entry.destination;
  (groups[key] ??= []).push(entry);
  return groups;
}, {}));

const selected = computed(() => entries.value.find(row => row.id === selectedId.value));
const stateLabels: Record<State, string> = { pending: 'Pending', accepted: 'Accepted', failed: 'Failed' };

async function reload(): Promise<void> {
  if (loading.value) return;
  loading.value = true;
  failure.value = null;
  try {
    entries.value = await props.load();
    emit('refresh', entries.value);
  } catch (error: unknown) {
    failure.value = error instanceof Error ? error.message : 'Unknown refresh error';
  } finally {
    loading.value = false;
  }
}

function open(entry: Shipment) {
  selectedId.value = entry.id;
  emit('open', entry.id);
}

function formatDate(value: string): string {
  return new Intl.DateTimeFormat('en', { dateStyle: 'medium', timeStyle: 'short' }).format(new Date(value));
}

watch(() => props.initial, value => { entries.value = [...value]; });
onMounted(() => { timer = setInterval(reload, 45_000); });
onUnmounted(() => { if (timer) clearInterval(timer); });
</script>

<template>
  <main class="queue" :aria-busy="loading">
    <header class="toolbar">
      <div><span class="eyebrow">配送 · Fulfillment</span><h1>Shipment queue</h1></div>
      <button :disabled="loading" @click.prevent="reload">{{ loading ? 'Loading…' : 'Refresh' }}</button>
    </header>

    <p v-if="failure" class="error" role="alert">{{ failure }}</p>
    <form class="filters" @submit.prevent="reload">
      <label>Search <input v-model.trim="query" type="search" placeholder="Reference or destination" /></label>
      <label>State
        <select v-model="stateFilter">
          <option value="all">All states</option>
          <option v-for="(label, value) in stateLabels" :key="value" :value="value">{{ label }}</option>
        </select>
      </label>
    </form>

    <p class="count">{{ filtered.length }} shipments in {{ Object.keys(grouped).length }} destinations.</p>

    <section v-for="(shipments, destination) in grouped" :key="destination" class="destination">
      <h2>{{ destination }}</h2>
      <table>
        <thead><tr><th>Reference</th><th>Units</th><th>Status</th><th>Updated</th></tr></thead>
        <tbody>
          <tr v-for="entry in shipments" :key="entry.id" :class="{ selected: selectedId === entry.id }">
            <td><button class="link" @click="open(entry)">{{ entry.id }}</button></td>
            <td class="number">{{ entry.count }}</td>
            <td><span :class="['badge', `badge--${entry.state}`]">{{ stateLabels[entry.state] }}</span></td>
            <td>{{ formatDate(entry.updatedAt) }}</td>
          </tr>
        </tbody>
      </table>
    </section>
    <p v-if="!filtered.length" class="empty">No matching shipments.</p>
    <aside v-if="selected" class="details">
      <strong>{{ selected.id }}</strong><p>{{ selected.count }} units to {{ selected.destination }}</p>
      <button @click="selectedId = null">Close</button>
    </aside>
  </main>
</template>

<style scoped lang="scss">
$border: #d9e1ee;
.queue { display: grid; gap: 1rem; padding: 1.5rem; color: #172033; }
.toolbar, .filters { display: flex; align-items: center; flex-wrap: wrap; gap: 1rem; }
.toolbar { justify-content: space-between; }
.eyebrow { color: #69788a; font-size: .75rem; }
.destination {
  border: 1px solid $border;
  border-radius: .75rem;
  padding: 1rem;
  table { width: 100%; border-collapse: collapse; }
  th, td { padding: .75rem; border-bottom: 1px solid $border; text-align: start; }
  .selected { background: #eff6ff; }
}
.number { font-variant-numeric: tabular-nums; }
.error { color: #b91c1c; }
.link { background: transparent; color: #2563eb; border: 0; cursor: pointer; }
.badge { border-radius: 1rem; padding: .125rem .5rem; background: #edf2f7; }
.badge--accepted { color: #166534; }
.badge--failed { color: #991b1b; }
.details { border: 1px solid $border; padding: 1rem; border-radius: .5rem; }
</style>
