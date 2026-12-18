import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";

const LEVELS = ["critical", "major", "minor"];

function Badge({ level, children }) {
  const kind = LEVELS.includes(level) ? level : "unknown";
  return (
    <span className={`badge badge--${kind}`} data-level={kind}>
      <span aria-hidden="true">●</span> {children ?? kind}
    </span>
  );
}

function IncidentRow({ incident, selected, onSelect }) {
  const { id, title, level, startedAt, owner } = incident;
  return (
    <button className={`incident ${selected ? "is-selected" : ""}`}
      onClick={() => onSelect(id)} aria-current={selected ? "true" : undefined}>
      <Badge level={level} />
      <section className="incident__summary">
        <strong>{title}</strong>
        <time dateTime={startedAt}>{new Date(startedAt).toLocaleString()}</time>
        <small>{owner?.displayName ?? "Unassigned"}</small>
      </section>
    </button>
  );
}

function groupByLevel(incidents) {
  return incidents.reduce((groups, incident) => {
    const list = groups.get(incident.level) || [];
    list.push(incident);
    groups.set(incident.level, list);
    return groups;
  }, new Map());
}

export default function IncidentDashboard({ source, initialLevel = "all" }) {
  const [items, setItems] = useState([]);
  const [level, setLevel] = useState(initialLevel);
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState(null);
  const [error, setError] = useState(null);
  const filterInput = useRef(null);

  const refresh = useCallback(async signal => {
    try {
      const data = await source.fetchIncidents({ signal });
      setItems(Array.isArray(data) ? data : []);
      setError(null);
    } catch (failure) {
      if (!signal.aborted) setError(failure.message);
    }
  }, [source]);

  useEffect(() => {
    const controller = new AbortController();
    refresh(controller.signal);
    return () => controller.abort();
  }, [refresh]);

  useEffect(() => {
    function onKeyDown(event) {
      if (event.key === "/" && event.target === document.body) {
        event.preventDefault();
        filterInput.current?.focus();
      }
    }
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, []);

  const visible = useMemo(() => {
    const needle = query.trim().toLocaleLowerCase();
    return items.filter(item =>
      (level === "all" || item.level === level) &&
      item.title.toLocaleLowerCase().includes(needle)
    );
  }, [items, level, query]);

  const grouped = useMemo(() => groupByLevel(visible), [visible]);
  const detail = items.find(item => item.id === selected);

  return (
    <article className="dashboard" aria-label="Tableau des incidents">
      <header>
        <h1>Incident dashboard — 運用</h1>
        <label htmlFor="search">Filter incidents</label>
        <input id="search" ref={filterInput} value={query}
          onChange={({ target }) => setQuery(target.value)} />
        <select value={level} onChange={event => setLevel(event.target.value)}>
          <option value="all">All levels</option>
          {LEVELS.map(value => <option key={value} value={value}>{value}</option>)}
        </select>
      </header>
      {error && <p role="alert">{error}</p>}
      {!visible.length && <p>No matching incidents.</p>}
      {[...grouped.entries()].map(([name, incidents]) => (
        <section key={name} aria-label={name}>
          <h2>{name} ({incidents.length})</h2>
          <div role="list">
            {incidents.map(incident => (
              <IncidentRow key={incident.id} {...{ incident }}
                selected={incident.id === selected} onSelect={setSelected} />
            ))}
          </div>
        </section>
      ))}
      {detail && (
        <aside>
          <h3>{detail.title}</h3>
          <pre>{JSON.stringify(detail.metadata, null, 2)}</pre>
          <button onClick={() => setSelected(null)}>Close detail</button>
        </aside>
      )}
    </article>
  );
}
