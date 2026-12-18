#set page(margin: (x: 20mm, y: 18mm), paper: "a4")
#set text(font: "Libertinus Serif", size: 10.5pt, lang: "en")
#set heading(numbering: "1.1")
#set par(justify: true, leading: 0.65em)

#let accent = rgb("2563eb")
#let muted = rgb("64748b")
#let report-title = "Weekly inventory review"
#let issue-date = datetime(year: 2025, month: 2, day: 7)
#let records = (
  (depot: "North", shipped: 132, pending: 9, returned: 6),
  (depot: "South", shipped: 88, pending: 15, returned: 4),
  (depot: "西仓", shipped: 54, pending: 3, returned: 1),
)

#let total(key) = records.map(row => row.at(key)).sum()
#let badge(name, value, fill: accent) = block(
  radius: 5pt,
  fill: fill.lighten(86%),
  inset: 9pt,
  [#text(fill: muted, size: 8pt, name) \
  #text(fill: fill, size: 16pt, weight: "bold", str(value))]
)

#align(center)[
  #text(size: 22pt, weight: "bold", fill: accent, report-title) \
  Operations · #issue-date.display("[month repr:long] [day], [year]")
]

#grid(
  columns: (1fr, 1fr, 1fr),
  gutter: 8pt,
  badge("Shipped", total("shipped")),
  badge("Pending", total("pending"), fill: rgb("d97706")),
  badge("Returned", total("returned"), fill: rgb("dc2626")),
)

= Overview <overview>

This report summarizes changes across all depots. The detailed table in
@tbl-regional records units completed and items requiring investigation.
Items with unusual counts receive an additional review before the next reporting period.

#figure(
  table(
    columns: (1.2fr, 1fr, 1fr, 1fr),
    stroke: none,
    fill: (_, y) => if calc.rem(y, 2) == 0 { luma(96%) },
    table.header([*Depot*], [*Shipped*], [*Pending*], [*Returned*]),
    ..records.map(row => (
      row.depot, str(row.shipped), str(row.pending), str(row.returned)
    )).flatten(),
    [*Total*], [*#total("shipped")*], [*#total("pending")*], [*#total("returned")*],
  ),
  caption: [Regional inventory activity during the review window.],
) <tbl-regional>

= Validation

#let completed = total("shipped")
#let delayed = total("pending")
#let throughput = completed / (completed + delayed)

The completion ratio is calculated as:

$ rho = frac(q_"completed", q_"completed" + q_"pending") $

Completion was #str(calc.round(throughput * 100, digits: 1))%. The definition
excludes returns because they are separately tracked after delivery.

== Example manifest

```json
{
  "depot": "North",
  "revision": 42,
  "status": "verified",
  "quantity": 132
}
```

#block(stroke: accent, inset: 10pt, radius: 4pt)[
  *Operator checklist* \
  - Confirm that the snapshot time precedes the reporting cut-off.
  - Inspect revisions with multiple conflicting updates.
  - Attach the verification journal to the review record.
]

_Prepared for the internal operations meeting._
