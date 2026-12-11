# Display languages

Loog's own text is English. A package can add a display language; installing it
needs no change to, or release of, Loog. The application knows no language by
name: it reads a catalog, matches a tag and shows the replacement.

## Contribution

```json
"contributes": { "locales": [{
  "id": "acme.lang.fr.catalog",
  "tag": "fr",
  "label": "Français",
  "path": "locales/fr.json"
}] }
```

- `id` is a resource id, namespaced by the package like every other resource.
- `tag` is the language tag a user selects with: 2–35 ASCII letters, digits and
  `-`, starting with a letter. Matching ignores case.
- `label` is the language's own name (1–64 characters, one line). The package
  supplies it, so the application contains no language names.
- `path` is a JSON object of English text to its replacement. Files are at most
  1 MiB, 20,000 entries, keys at most 512 bytes and values at most 4096 bytes.
  Empty keys or values are skipped; a non-text value rejects the file with the
  reason shown on the extension's page. Other resources of the package still load.

A package with only `locales` needs no component, grant or trusted folder. The
category is `Language Packs`.

## Selection

The user setting `ui_language` holds the tag (`null` keeps English). Like the
interface scale it cannot be set per project. The tag may be set before its
package has loaded; the language applies as soon as a stopped, disabled or
removed package is gone or a loaded one offers it. When two packages offer the
same tag the one with the lowest package id is used.

## Lookup

`features::localization::tr(text)` returns the replacement, or `text` when the
selected language has none. An incomplete catalog is therefore harmless.
`tr_with(text, &[("name", value)])` additionally replaces `{name}` placeholders
once, without searching inserted values. `tr_dynamic` serves text only known at
run time. `revision()` changes whenever lookups may return different text.

Source text is the key, so a catalog written against one version keeps working
for every sentence that did not change.

## Not done yet

Call sites still contain literal English; they move to `tr` in batches. The
prompt to switch after installing a package, the command that selects a
language and hot re-rendering on change are separate steps.
