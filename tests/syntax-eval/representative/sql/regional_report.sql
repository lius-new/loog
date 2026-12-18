-- Analytical report on demo inventory schema, intended to run read-only.
WITH parameters AS (
    SELECT date_trunc('day', now()) - INTERVAL '30 days' AS start_date,
           date_trunc('day', now()) AS end_date
), daily AS (
    SELECT warehouse_id, sku, date_trunc('day', occurred_at) AS day,
           SUM(GREATEST(before_count - after_count, 0)) AS shipped,
           SUM(GREATEST(after_count - before_count, 0)) AS restocked,
           COUNT(*) AS events
    FROM inventory.stock_event, parameters
    WHERE occurred_at >= start_date AND occurred_at < end_date
    GROUP BY warehouse_id, sku, date_trunc('day', occurred_at)
), ranked AS (
    SELECT warehouse_id, sku, day, shipped, restocked, events,
           SUM(shipped) OVER (
               PARTITION BY warehouse_id, sku ORDER BY day
               ROWS BETWEEN 6 PRECEDING AND CURRENT ROW
           ) AS weekly_shipped,
           DENSE_RANK() OVER (PARTITION BY warehouse_id, day ORDER BY shipped DESC) AS demand_rank
    FROM daily
), totals AS (
    SELECT d.warehouse_id, d.sku, SUM(shipped) AS shipped,
           SUM(restocked) AS restocked, COUNT(*) AS active_days,
           MAX(weekly_shipped) AS peak_week
    FROM ranked AS d
    GROUP BY d.warehouse_id, d.sku
)
SELECT w.code AS "warehouse", s.sku, s.available,
       COALESCE(t.shipped, 0) AS shipped_in_period,
       COALESCE(t.restocked, 0) AS restocked_in_period,
       CASE
           WHEN s.available = 0 THEN 'out of stock'
           WHEN s.available < COALESCE(t.peak_week, 0) THEN 'replenish'
           ELSE 'normal'
       END AS recommendation,
       jsonb_build_object('active_days', COALESCE(t.active_days, 0),
                          'location_name', w.label, 'tags', w.settings->'tags') AS details
FROM inventory.stock s
JOIN inventory.warehouse w ON w.id = s.warehouse_id
LEFT JOIN totals t ON (s.warehouse_id, s.sku) = (t.warehouse_id, t.sku)
WHERE w.active = TRUE
ORDER BY shipped_in_period DESC, w.code, s.sku;

-- Include a summary even for warehouses with no expired reservations.
SELECT w.code,
       COUNT(r.id) FILTER (WHERE r.state = 'confirmed') AS confirmed,
       COUNT(r.id) FILTER (WHERE r.valid_until < now() AND r.state = 'pending') AS expired_pending,
       percentile_cont(0.5) WITHIN GROUP (ORDER BY r.amount) AS median_amount
FROM inventory.warehouse w
LEFT JOIN inventory.reservation r ON r.warehouse_id = w.id
GROUP BY GROUPING SETS ((w.code), ())
ORDER BY w.code NULLS LAST;
