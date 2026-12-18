import React, { useEffect, useMemo, useReducer, useState } from 'react';

type Status = 'ready' | 'low' | 'empty';
interface ReportRow {
  id: string;
  name: string;
  region: string;
  demand: number;
  stock: number;
}
type ViewState = { kind: 'loading' } | { kind: 'error'; message: string } | { kind: 'ready'; rows: ReportRow[] };
type Action = { type: 'load' } | { type: 'received'; rows: ReportRow[] } | { type: 'failed'; message: string };

function reducer(state: ViewState, action: Action): ViewState {
  switch (action.type) {
    case 'load': return { kind: 'loading' };
    case 'received': return { kind: 'ready', rows: action.rows };
    case 'failed': return { kind: 'error', message: action.message };
  }
}

const statusOf = (row: ReportRow): Status => row.stock === 0 ? 'empty' : row.stock < row.demand ? 'low' : 'ready';
const labels = { ready: 'Ready', low: 'Replenish', empty: 'Empty' } satisfies Record<Status, string>;

interface Column<T> { key: keyof T; title: string; render?: (row: T) => React.ReactNode }
function Table<T extends { id: string }>({ rows, columns }: { rows: readonly T[]; columns: readonly Column<T>[] }) {
  return <table><thead><tr>{columns.map(column => <th key={String(column.key)}>{column.title}</th>)}</tr></thead>
    <tbody>{rows.map(row => <tr key={row.id}>{columns.map(column =>
      <td key={String(column.key)}>{column.render ? column.render(row) : String(row[column.key])}</td>)}
    </tr>)}</tbody></table>;
}

export interface DemandTableProps { load: (signal: AbortSignal) => Promise<ReportRow[]> }
export function DemandTable({ load }: DemandTableProps) {
  const [state, dispatch] = useReducer(reducer, { kind: 'loading' });
  const [search, setSearch] = useState('');
  const [status, setStatus] = useState<Status | 'all'>('all');

  useEffect(() => {
    const controller = new AbortController();
    dispatch({ type: 'load' });
    load(controller.signal).then(rows => dispatch({ type: 'received', rows }))
      .catch((error: unknown) => {
        if (!controller.signal.aborted) dispatch({ type: 'failed', message: error instanceof Error ? error.message : 'Unknown problem' });
      });
    return () => controller.abort();
  }, [load]);

  const rows = useMemo(() => state.kind === 'ready' ? state.rows
    .filter(row => status === 'all' || statusOf(row) === status)
    .filter(row => `${row.name} ${row.region}`.toLowerCase().includes(search.toLowerCase())) : [], [state, search, status]);

  const columns: Column<ReportRow>[] = [
    { key: 'name', title: 'Name' }, { key: 'region', title: 'Region' },
    { key: 'demand', title: 'Demand' }, { key: 'stock', title: 'Stock', render: row => <strong>{row.stock}</strong> },
    { key: 'id', title: 'Status', render: row => <span className={`badge badge--${statusOf(row)}`}>{labels[statusOf(row)]}</span> }
  ];

  return <section aria-busy={state.kind === 'loading'}>
    <header><p>库存 · Demand</p><h1>Demand report</h1></header>
    <form onSubmit={event => event.preventDefault()}>
      <label>Search <input value={search} onChange={event => setSearch(event.target.value)} /></label>
      <label>Status <select value={status} onChange={event => setStatus(event.target.value as Status | 'all')}>
        <option value="all">All</option>{Object.entries(labels).map(([key, label]) => <option key={key} value={key}>{label}</option>)}
      </select></label>
    </form>
    {state.kind === 'error' && <p role="alert">{state.message}</p>}
    {state.kind === 'loading' && <p>Loading…</p>}
    {state.kind === 'ready' && (rows.length ? <Table rows={rows} columns={columns} /> : <p>No matching items</p>)}
  </section>;
}
