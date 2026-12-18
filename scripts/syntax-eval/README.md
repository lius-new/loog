# Syntax evaluation

Run from the repository root with Node and the Rust toolchain. This is an
opt-in verification workflow using the ordinary highlighter and the actual
viewport cache in the application test binary.

```sh
node scripts/syntax-eval/evaluate.mjs --offline --out .tmp/syntax-eval
node scripts/syntax-eval/evaluate.mjs --offline --render --out .tmp/syntax-eval-visual
node --test scripts/syntax-eval/score.test.mjs
```

`--release` selects the release profile. Keep the profile, CPU, fixture,
cache state, and sample count fixed when comparing timing. `--render` also
uses the existing palette-sheet probe to render every rich sample in the dark
and light palettes. Generated artifacts go into the specified output directory.

## Representative source corpus and complexity

A plugin evaluation needs substantial, realistic source files that exercise the
language's grammar in context. Keep focused regression cases for precise role
assertions and include complete, idiomatic files from working codebases for
end-to-end and visual review. Preserve imports, declarations, surrounding scopes,
related methods, references and the original file context. Record the source
revision and freeze each evaluation corpus before comparing implementations.

For general-purpose programming languages, prioritize several independent full
files, typically hundreds of lines when that reflects normal project code.
Configuration, markup and domain-specific languages should use realistically
structured documents of their own natural size. Source size is a supporting
indicator; meaningful syntax and context coverage determine corpus adequacy.
Repeated copies of the same construct are useful for timing workloads and count
as one syntax scenario when evaluating language coverage.

Review the corpus for applicable scenarios such as:

- Types, constructors, functions, methods, parameters, local and global
  variables, constants, properties, modules and other language-specific roles.
- Declarations and references, function and method calls, member access,
  identically spelled identifiers with different roles, and nested scopes.
- Generics, inheritance, annotations, closures, lambdas, pattern matching,
  macros, decorators, attributes and other language-specific declaration forms.
- Multi-line and nested constructs, escape sequences, raw strings, interpolation,
  regular expressions, comments, documentation and code-like text inside them.
- Full embedded-language documents, including markup, script and style regions,
  fenced code and language switching at their real boundaries.
- Unicode identifiers and literals, mixed whitespace, CRLF, malformed or
  incomplete edits, recovery and long lines in realistic surrounding code.

Repeated role annotations should cover different occurrences and syntactic
contexts. For important roles, aim to include a declaration, a use or reference,
and an ambiguous or nested context where applicable. Include explicit negative
examples wherever ordinary text and colored constructs can be distinguished.
The visual audit should show these occurrences together in the same substantial
file wherever possible, using consistent role outline colors and independent
expected labels even when the implementation assigns an incorrect role.

Record the number and sizes of representative files, the applicable scenario
coverage and the occurrence counts per role and context. Identify uncovered or
inapplicable features explicitly. Report focused-case accuracy and representative
full-file accuracy as separate corpus results; inspect failures against the
source context before changing a grammar or highlight query. Preserve a set of
independent full files for validation after tuning to the development corpus.

The initial corpus contains 122 focused labeled cases and 58 rich synthetic
samples (35–159 lines each). It establishes a reproducible starting baseline.
Its role scores apply to its annotated ranges; comprehensive claims about
production plugin quality require expansion to representative full-file cases
and independently reviewed annotations.

## Full-file representative corpus

`tests/syntax-eval/representative/` contains larger, original project-style
source files with normal source file extensions, organized by language. The
manifest records source hashes, line and nonblank-line counts, and applicable
syntax features. UTF-8 is used throughout; the request normalizes checkout CRLF
to LF to give the same frozen source identity on different Git platforms.

Prepare any language selection for the native syntax probe, without running
the highlighter yet:

```sh
node scripts/syntax-eval/representative.mjs --languages go --out .tmp/representative-go
```

When the actual language packages are available, measure these complete files
and generate the familiar side-by-side visual audit:

```sh
node scripts/syntax-eval/representative.mjs --languages go --packs /path/to/packages --visual --offline --out .tmp/representative-go
```

Omit `--languages` to use the entire corpus. `--measure` runs the syntax probe
without producing images, while `--visual` also renders both themes. The
representative files currently use observed-role comparisons and structural
and viewport checks. Independent full-file labels must be established before
their role accuracy is included in a quantitative F1 score. The original
58-language labeled baseline remains separately reproducible.

## Gold annotations

`tests/syntax-eval/gold/` contains independently authored expected roles. It
covers all built-in descriptions, including their aliases as represented by the
canonical built-in name. These cases were composed by agents from the language
syntax and have not undergone external expert review. No highlighter output was
used to derive these labels. Review disputed labels against language syntax;
keep corpus changes separate from changes to the highlighter, and establish a
new baseline if the corpus changes.

Each case has an ID, a scenario kind, and ordered source segments. Strings are
unscored source; `[role, text]` labels a literal region, and `[null, text]` is
an explicit expected plain-text region. Concatenate the segments to obtain the
source. Use the canonical 25 roles from `HighlightId`. CR and LF do not carry a
visible glyph and are excluded from the accuracy calculation, even if a
multi-line annotation includes them. Unknown context can be left unscored.

The scorer compares every Unicode scalar in an annotated region to the actual
class at its UTF-8 byte range. An entirely correct annotation earns one TP for
its role. A missed annotation earns one FN; each distinct incorrectly predicted
non-plain role in the region earns one FP. Explicit plain-text negatives count
in exact accuracy and the negative false-color rate. Scores for individual
characters are also retained. This permits spans to be split or coalesced by
the renderer and does not charge unannotated source for a semantic error.
Structural validation of every returned range, including coverage, ordering
and UTF-8 boundaries, is separate from role scoring. Rich samples are unlabelled
and report their diagnostic colored-character ratio, timing, and consistency.

## Installed language packages

The same corpus can test real Tree-sitter language packages (a directory holding
the enabled package directories). The probe uses the package registry and the
same injection layers as the editor. The `--grammars` option accepts a JSON map
of canonical corpus language names to grammar names for package-specific aliases.

```sh
node scripts/syntax-eval/evaluate.mjs --packs /path/to/packages --out .tmp/syntax-eval-packs --compare tests/syntax-eval/baseline/builtin-3e78a40c.json
```

Expected roles are shared between both engines. Package errors and unavailable
grammars are reported as incomplete cases. Package JSON, query and WebAssembly
files are hashed in the run metadata. Comparison requires an identical corpus
hash, reports the previous engine used as the reference, and permits comparison
of a newly installed plugin against the original built-in baseline. The plugin
probe currently measures whole-sample role output and its elapsed time, including
embedded languages. Plugin incremental/view-specific performance is a separate
benchmark and is not inferred from these results.

## Outputs

- `request.json`: the exact source, explicit annotations and optional grammar.
- `measurements.json`: observed spans, stability results and raw timings.
- `baseline.json`: per-language, role, case-kind, and aggregate accuracy, timing
  distributions, target status, run identity and theme contrast.
- `details.json`: every mismatched label with source location, expected and
  observed roles, structural failures and per-case results.
- `report.md`: readable summary, including all languages and performance.
- `renders/`: optional images of the rich samples and color legends.

Cold and warm measurements use 40-line viewport requests on approximately
10 KiB, 100 KiB and 1 MiB repeated rich samples, with no GUI frames or background
checkpoint preparation. The cold far jump starts with an empty viewport cache.
Reverse, repeat, edit and undo compare actual viewport tokens against a fresh
sequential scan on each case. The stress case requests 4096- and 4097-byte lines
to expose the built-in long-line policy separately from gold role accuracy.
Targets in the report describe desired quality and do not make a baseline run
fail merely for measuring deficiencies. Native input-to-present and process
memory require additional benchmarks.

To re-score data without running Rust again, pass `--raw` with an evaluation's
`measurements.json`. The request fingerprint must match exactly.

For a separate native editor input-to-present measurement, run the existing
real-window benchmark using a reproducible Go fixture of 46,002 lines:

```sh
node scripts/syntax-eval/native-go.mjs --offline --out .tmp/syntax-eval-native
```

It creates an isolated application profile, drives the editor actions and records
the raw frame samples, input latency distributions, effective FPS, fixture hash
and a readable summary. The native workload currently covers built-in Go only;
it complements the per-language syntax timing, which covers all 58 languages.

## Visual role review

`--visual` adds `visual-review/index.html` to a numeric evaluation. The viewer
works from the actual measured UTF-8 spans and native offscreen PNGs of the
same samples in each engine and theme. It does not re-score from image colors.
For a previous evaluation, render and annotate its verified request/measurement
pair without repeating the numeric benchmarks:

```sh
node scripts/syntax-eval/evaluate.mjs --packs /path/to/packages --visual --out .tmp/syntax-eval-packs
node scripts/syntax-eval/visual-audit.mjs --run-dir .tmp/syntax-eval-packs --languages go,javascript,python --out .tmp/visual-review --offline
```

Open `index.html` locally. Choose any language, case, theme and role to outline
every occurrence of that role simultaneously on both images. Gold mode follows
independent expected ranges even when a role is missing or assigned incorrectly.
Observed mode follows the union of actual role ranges, including locations
colored by only one engine; without independent labels these are differences.
Click an outline to inspect its expected and actual roles, and optionally show
just the differences. Outline colors can either distinguish roles or the
comparison result; dashed outlines retain the status distinction in role mode.
The export buttons create standalone annotated PNG and SVG images.
The `examples/` folder also contains standalone side-by-side annotated SVGs
selected from repeated semantic roles in the measured cases.

The renderer derives grapheme coordinates from Loog's shaped editor line and
caret layout. Tabs and multibyte text share the same physical pixel coordinate
space for both images; line breaks have no drawn glyph. The outlines sit above
the unchanged rendered syntax colors. The underlying PNGs and geometry remain
available for independent inspection. An unavailable or failed plugin has an
explicit empty-side status and never substitutes the fallback image.

`--themes aura-dark,aura-light` chooses palettes; `--gold-only` or `--rich-only`
selects an annotation corpus. The default reviews both rich and gold samples.
Oversized stress fixtures and rendering benchmarks are handled by the numeric
evaluation, so their layout does not create unnecessarily huge visual sheets.

## Iterating on one language plugin

Score the complete representative files and existing focused gold cases for a
single grammar, with optional independent labels on the editor's rich sample.
The annotation file binds each case to its normalized source SHA-256 and records
sorted UTF-8 ranges, expected roles and exact source text. Unlabelled regions
remain available for visual inspection. For example, after building Bash:

```sh
node scripts/syntax-eval/language-audit.mjs --annotations tests/syntax-eval/representative-annotations/shell.json --rich tests/syntax-eval/representative-annotations/shell-rich.json --grammar bash --packs /path/to/original/packages --out .tmp/bash-before --offline --visual
node scripts/syntax-eval/language-audit.mjs --annotations tests/syntax-eval/representative-annotations/shell.json --rich tests/syntax-eval/representative-annotations/shell-rich.json --grammar bash --packs /path/to/updated/packages --out .tmp/bash-after --compare .tmp/bash-before/summary.json --offline --visual
```

`summary.json` includes separate focused, representative and rich scores, role
confusion, every label error, raw package fingerprints, and fixed and regressed
ranges. Comparison requires an identical request hash. Select a role in each
visual review to circle all of its labelled occurrences across the full file.
For a single offline view with the fallback, original plugin and updated plugin
side by side, use the two measured visual directories:

```sh
node scripts/syntax-eval/compare-visuals.mjs .tmp/bash-before/visual-review .tmp/bash-after/visual-review .tmp/bash-comparison
```

The generated page uses the actual native renders and their verified matching
source geometry. Choose a role to outline every labelled occurrence in all
three panels, or filter to the original or remaining errors.

## Parallel plugin workflow

[`plugin-workflow.md`](plugin-workflow.md) describes the coordinator and worker
commands for isolated baseline builds, independent full-file annotations,
numbered measured candidates, shared native test binaries, visual comparison,
repeated timing, and reviewed source integration. The workflow uses each
plugin's actual build script and supports frozen dependency packages and
per-file grammar selection.
