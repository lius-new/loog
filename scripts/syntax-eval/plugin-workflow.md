# Parallel language-plugin audit workflow

The coordinator runs this workflow from Loog. It reuses the quantitative and
native visual evaluators and keeps every language's source, build, annotations,
package snapshots, measurements, and candidate history isolated. Each extension
still builds through its own `build.mjs` and registration tests.

## Coordinator initialization

Use a short, writable working path, especially on Windows where some pinned
grammar source trees can exceed compiler path limits under a deep checkout.

```sh
node scripts/syntax-eval/plugin-workflow.mjs init --work-root WORK --plugins PLUGINS --cache-from PREVIOUS_BUILD
node scripts/syntax-eval/plugin-workflow.mjs plan --work-root WORK --plugins PLUGINS
node scripts/syntax-eval/plugin-workflow.mjs plan --work-root WORK --completed shell,c,cmake --batch-size 3 --json
```

`init` builds the native Loog test harness once, freezes a checksum-addressed
copy, and seeds verified dependency/source caches from any optional previous
build directory. An already compiled native test harness for this Loog revision
can be supplied using `--binary PATH`. All workers use the same binary. `plan`
lists the plugins in directory order, showing the built-in language name,
primary grammar and audit state. Allocate the next languages in that order.
The optional `--completed` list names previously completed plugins from earlier
sessions, and `--batch-size` groups the outstanding plugins for scheduling.
The built-in Less description currently has no matching plugin folder.

## One isolated worker per language

1. Independently annotate the representative source files and editor rich
   sample before examining the plugin's queries or output. Save the verified
   `annotations.json` and `rich.json` in `WORK/<language>/`. Use the
   `schemaVersion: 1` format from `tests/syntax-eval/representative-annotations/`.
   Record independent roles on UTF-8 byte boundaries in normalized LF source,
   preserve explicit ordinary-text negatives, and include actual complex
   declarations and uses across the complete files.
   `gold-builder.mjs` can load the frozen corpus and convert independent
   language-specific source-character ranges to validated UTF-8 byte ranges.
   Its `saveGold(language, directory, classify)` helper writes both annotation
   documents using a semantic classifier supplied by the worker. It never
   obtains expected roles from measured highlighter output.
2. Run the phases below. The baseline is built from the plugin's Git tree,
   and the candidate is a separate staging directory. Edit only the candidate
   source under `WORK/<language>/c/`.

```sh
node scripts/syntax-eval/plugin-workflow.mjs prepare --work-root WORK --language cpp
node scripts/syntax-eval/plugin-workflow.mjs baseline --work-root WORK --language cpp
# Examine baseline/audit/summary.json and edit the candidate c/ tree.
# Optional fast query-only measurement using the already built parser.
node scripts/syntax-eval/plugin-workflow.mjs probe --work-root WORK --language cpp
node scripts/syntax-eval/plugin-workflow.mjs trial --work-root WORK --language cpp
# Iterate trial as needed, then select the measured candidate.
node scripts/syntax-eval/plugin-workflow.mjs finish --work-root WORK --language cpp --trial 001
```

`prepare` builds and extracts the original package and prepares the independent
candidate. `baseline` measures the frozen corpus. Each `trial` runs the
registration tests, builds and extracts the real installation package, and
records a numbered immutable source snapshot, package checksum, native spans,
role scores, corrected and regressed annotation ranges, and build logs. The
request hash and native runner hash must match during comparisons. For a
multi-grammar plugin, representative file suffixes select the declared grammar
when appropriate, for example TypeScript `.tsx` files use the TSX parser.

`probe` is a fast optional iteration that copies a verified package snapshot
and substitutes only directly packaged, existing query files. Parser, package
configuration and build changes require a full `trial`. A probe can guide
further edits, and cannot be selected by `finish` or `apply`; the chosen
candidate still goes through the real release-shaped build and measurement.

When a plugin relies on other installed grammars to highlight embedded regions,
pass `--extra-packs DIRECTORY` during `prepare` to freeze the same extracted
dependency packages for baseline and candidate. A prebuilt but unmeasured
plugin can freeze its dependencies in a second `prepare` invocation. The
dependency set stays fixed after the first baseline measurement.

`finish` renders both measured packages using the shared native test runner,
produces the triple-panel role review, and writes a complete report with the
real candidate package and raw measurements to `review/<trial>/`. Optional
`--output DIRECTORY` chooses another destination. Preserve unresolved semantic
or parser limitations in `review-notes.md` in the language lane. Judge role
changes from source semantics, including cases where static query information
cannot establish a symbol's role. Independently correct any genuine gold error
with an explicit record and remeasure both versions.

The completion handoff includes the selected trial number, before/after scores,
corrected/regressed ranges, structural errors, remaining limitations, and review
directory. Workers operate only in their assigned lane. Shared Loog code,
gold sources, other plugins and the actual repositories are coordinated centrally.

## Coordinator verification and integration

Review the worker's complete report, important annotated images, and any
regressions. After parallel builds and renders have finished, run the separate
repeated timing phase serially for meaningful comparable samples. This avoids
treating concurrent build load as a latency regression.

```sh
node scripts/syntax-eval/plugin-workflow.mjs timing --work-root WORK --language cpp --trial 001
node scripts/syntax-eval/plugin-workflow.mjs finish --work-root WORK --language cpp --trial 001
node scripts/syntax-eval/plugin-workflow.mjs apply --work-root WORK --language cpp --trial 001
```

`timing` records three alternating whole-file native measurements for each
package. `finish` includes those results without rerendering unchanged inputs.
`apply` copies only the reviewed measured candidate source into its own plugin
folder. It checks that the original Git tree and working folder have not changed
and that the measured package and source snapshot still match. Keep the
independent gold alongside the runner's existing representative annotations in
Loog. Commits and releases remain explicit coordinator actions.

After review, the coordinator can finalize multiple selected trials in one
invocation. Wait until parallel workers have finished their builds and renders:

```sh
node scripts/syntax-eval/plugin-workflow-finalize.mjs --work-root WORK --output REPORTS cpp:002 csharp:002 css:002
```

The command validates each reviewed selection, records missing serial timing,
exports and verifies the visual report and package, applies the selected source
snapshot to that plugin folder, and integrates the frozen annotation sets. It
accepts explicit language and trial pairs, rejects newly regressed or structurally
invalid candidates, and supports resuming a previously completed selection
without rewriting its integrated source. Each report includes an acceptance
receipt with the exact scores, candidate package checksum and image count.

When other language tasks are still running, pass `--defer-timing` to accept
the verified source and visual evidence immediately and record a pending timing
receipt. Re-run the same selected language/trial pairs without `--defer-timing`
during a quiet window to complete the independent serial timing and refresh
their reports. All queued timings must be completed before declaring the entire
audit finished. This avoids making already available workers wait on a slow
cold-start probe for an unrelated language.

Refresh the cumulative audit index after each accepted batch:

```sh
node scripts/syntax-eval/plugin-workflow-summary.mjs --work-root WORK --output REPORTS --completed shell,c,cmake
```

The report directory can include the earlier language reviews; the command
checks paired request hashes and score totals and writes `overview.md`,
`progress.json`, and the remaining `batch-plan.json`. The index records missing
repeat timings explicitly, verifies the exported archives by SHA-256 and reports
aggregate semantic-role metrics and representative-source annotation coverage.
