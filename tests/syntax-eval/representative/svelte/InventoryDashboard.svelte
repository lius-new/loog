<script lang="ts">
  import { onMount } from 'svelte';

  type Status = 'ok' | 'low' | 'empty';
  interface Stock {
    id: string;
    label: string;
    amount: number;
    depot: string;
    threshold?: number;
  }

  export let items: Stock[] = [];
  export let refresh: () => Promise<Stock[]> = async () => items;

  let query = '';
  let location = 'all';
  let loading = false;
  let sortBy: 'label' | 'amount' = 'label';
  let selected: Stock | null = null;
  let error = '';

  const statusOf = ({ amount, threshold = 10 }: Stock): Status =>
    amount === 0 ? 'empty' : amount < threshold ? 'low' : 'ok';

  $: depots = [...new Set(items.map(item => item.depot))].sort();
  $: filtered = items
    .filter(item => location === 'all' || item.depot === location)
    .filter(item => item.label.toLowerCase().includes(query.trim().toLowerCase()))
    .sort((a, b) => sortBy === 'amount' ? a.amount - b.amount : a.label.localeCompare(b.label));
  $: lowCount = filtered.filter(item => statusOf(item) !== 'ok').length;
  $: total = filtered.reduce((sum, item) => sum + item.amount, 0);

  async function reload() {
    loading = true;
    error = '';
    try {
      items = await refresh();
      selected = selected && (items.find(item => item.id === selected?.id) ?? null);
    } catch (cause) {
      error = cause instanceof Error ? cause.message : 'Unable to refresh inventory';
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    const timer = window.setInterval(reload, 60_000);
    return () => window.clearInterval(timer);
  });
</script>

<svelte:head>
  <title>Inventory dashboard</title>
</svelte:head>

<section class="dashboard" aria-busy={loading}>
  <header>
    <div><p class="eyebrow">库存 · Inventory</p><h1>Depot overview</h1></div>
    <button disabled={loading} on:click={reload}>
      {loading ? 'Loading…' : 'Refresh'}
    </button>
  </header>

  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}

  <div class="controls">
    <label>Search <input type="search" bind:value={query} placeholder="SKU or item" /></label>
    <label>Depot
      <select bind:value={location}>
        <option value="all">All depots</option>
        {#each depots as depot (depot)}
          <option value={depot}>{depot}</option>
        {/each}
      </select>
    </label>
    <label>Sort
      <select bind:value={sortBy}>
        <option value="label">Name</option><option value="amount">Amount</option>
      </select>
    </label>
  </div>

  <p class="summary"><strong>{total}</strong> units across {filtered.length} items;
    <span class:warning={lowCount > 0}>{lowCount} items need review</span>.</p>

  {#if filtered.length > 0}
    <table>
      <thead><tr><th>Item</th><th>Depot</th><th>Quantity</th><th>Status</th></tr></thead>
      <tbody>
        {#each filtered as item (item.id)}
          <tr class:active={selected?.id === item.id}>
            <td><button class="link" on:click={() => selected = item}>{item.label}</button></td>
            <td>{item.depot}</td><td class="number">{item.amount}</td>
            <td><span class="badge" class:warning={statusOf(item) !== 'ok'}>{statusOf(item)}</span></td>
          </tr>
        {/each}
      </tbody>
    </table>
  {:else}
    <p class="empty">No matching inventory items.</p>
  {/if}

  {#if selected}
    <aside><strong>{selected.label}</strong><p>{selected.amount} in {selected.depot}</p>
      <button on:click={() => selected = null}>Close details</button></aside>
  {/if}
</section>

<style>
  .dashboard { display: grid; gap: 1rem; padding: 1.25rem; color: #172033; }
  header, .controls { display: flex; gap: 1rem; flex-wrap: wrap; align-items: center; }
  header { justify-content: space-between; }
  .eyebrow { letter-spacing: .08em; font-size: .75rem; color: #64748b; }
  table { border-collapse: collapse; width: 100%; }
  th, td { border-bottom: 1px solid #dde4ee; padding: .75rem; text-align: start; }
  .number { font-variant-numeric: tabular-nums; }
  .warning { color: #b45309; }
  .active { background: #eff6ff; }
  .badge { padding: .125rem .5rem; border-radius: 1rem; background: #f0f4f8; }
  .error { color: #b91c1c; }
  .link { border: 0; color: #2563eb; background: transparent; cursor: pointer; }
  aside { border: 1px solid #cbd5e1; border-radius: .5rem; padding: 1rem; }
  @media (max-width: 600px) { .controls { align-items: stretch; flex-direction: column; } }
</style>
