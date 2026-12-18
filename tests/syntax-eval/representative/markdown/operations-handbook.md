---
title: Harbor Operations Handbook
edition: draft
owners:
  - telemetry-team
  - support-fixture
tags: [operations, telemetry]
---

# Harbor Operations Handbook

The **fixture observer** collects health events from demonstration stations.
This guide records a repeatable process for troubleshooting and inspecting data.

> Keep the original event payload available while diagnosing an alert.
>
> Changes should appear in the audit trail before reaching observers.

## Service topology

| Service | Endpoint | Responsibility | State |
|:--------|:---------|:---------------|:------|
| Collector | `/v1/events` | Validate and forward events | active |
| Archive | `/v2/archive` | Preserve normalized records | active |
| Preview | `/preview` | Render development data | optional |

See [Configuration](#configuration) and [Response workflow](#response-workflow).
An example endpoint is <https://example.invalid/observer>.

## Configuration

The configuration below enables local archival and disables forwarding.

```yaml
observer:
  enabled: true
  sources:
    - name: station-north
      protocol: file
      path: ./fixtures/north.jsonl
  archive:
    path: ./var/archive
    format: jsonl
    compress: true
```

Use `observer --config profile.yaml` to inspect the effective configuration.

## Response workflow

1. Confirm the alert code.
   - Verify that the sender is known.
   - Record the observation timestamp.
2. Inspect the raw event.
   1. Compare the expected schema.
   2. Check that retries have a bounded delay.
3. Close the incident with the observation report.

- [x] Event received
- [ ] Archive verified
- [ ] Follow-up assigned

### Inspecting the records

The following Python routine lists only unresolved records.

```python
from collections import Counter

def unresolved(records):
    counts = Counter(item["level"] for item in records if not item.get("resolved"))
    return sorted(counts.items(), key=lambda item: (-item[1], item[0]))

print(unresolved([{"level": "warning", "resolved": False}]))
```

The equivalent query can be run on the archive:

```sql
SELECT station, COUNT(*) AS unresolved_count
FROM events
WHERE resolved_at IS NULL
GROUP BY station
ORDER BY unresolved_count DESC;
```

### Annotating a finding

Use placeholders when recording an example incident.

```json
{
  "incident": "demo-42",
  "owner": null,
  "station": "north",
  "tags": ["calibration", "fixture"],
  "resolved": false
}
```

<details>
<summary>Interpretation guide</summary>
<p>Review repeated alerts, separated by <em>station</em> and by event source.</p>
<code>severity = warning</code>
</details>

A code fragment inside prose, such as `value = "not a heading"`, has no effect on the document outline.
Version 1.0 has ~~manual-only~~ automated archive inspection.

---

## Glossary

**Observation** — a recorded measurement or event from a station.

**Retry** — a bounded second delivery attempt.

Calibration uses a stable observation window.[^calibration]

[^calibration]: Compare each station over the same time interval before drawing conclusions.
