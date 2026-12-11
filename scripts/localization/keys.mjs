#!/usr/bin/env node
// Lists the English text the application can show in another display language, and
// checks a catalog against it. The application's source is the source of truth: text
// is looked up with `tr("…")`, `tr_with("…", …)` or `tr_dynamic(…)` in `src/`.
//
//   node scripts/localization/keys.mjs                    print every key as JSON
//   node scripts/localization/keys.mjs --check zh-CN.json report keys without text
//
// Exact keys are the literal arguments of `tr`, `tr_with` and `tr_dynamic`. Text that
// reaches `tr` through a table or a `match` is found as a candidate: a capitalised
// literal in a file that uses localization. Candidates may include text that is not
// shown (ids, test data); a catalog does not need to translate those, so `--check`
// lists them separately and does not fail on them.
//
// Commands, their groups and their descriptions are looked up at run time. Set
// LOOG_L10N_DUMP=<file> and run the ignored test `dump_translation_keys` to add them:
//   LOOG_L10N_DUMP=target/l10n-dynamic.json cargo test --bin Loog dump_translation_keys -- --ignored

import { readFileSync, readdirSync, statSync, existsSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(fileURLToPath(import.meta.url), '..', '..', '..');
const LITERAL = String.raw`"((?:[^"\\\n]|\\.)*)"`;
const CALL = new RegExp(String.raw`\b(?:tr|tr_with|tr_dynamic)\(\s*${LITERAL}`, 'g');
const ANY = new RegExp(LITERAL, 'g');

function unescape(text) {
  return text
    .replace(/\\u\{([0-9a-fA-F]+)\}/g, (_, hex) => String.fromCodePoint(parseInt(hex, 16)))
    .replace(/\\n/g, '\n')
    .replace(/\\t/g, '\t')
    .replace(/\\"/g, '"')
    .replace(/\\\\/g, '\\');
}

function files(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return files(path);
    return path.endsWith('.rs') ? [path] : [];
  });
}

// Source without test modules, whose literals are fixtures.
function production(text) {
  const at = text.search(/^#\[cfg\(test\)\]/m);
  return at < 0 ? text : text.slice(0, at);
}

function looksLikeText(text) {
  return (
    text.length >= 3 &&
    /^[A-Z]/.test(text) &&
    /[a-z]/.test(text) &&
    !/^[A-Z][A-Za-z0-9]*(::|\.)[A-Za-z]/.test(text) &&
    !text.includes('://') &&
    !text.includes('\\') &&
    !/^[A-Z0-9_ ]+$/.test(text) // headings such as "START" are exact keys when looked up
  );
}

const exact = new Set();
const candidates = new Set();
for (const file of files(join(root, 'src'))) {
  const text = production(readFileSync(file, 'utf8'));
  if (!/features::localization|localization::/.test(text) && !/\btr(_with|_dynamic)?\(/.test(text)) continue;
  for (const match of text.matchAll(CALL)) exact.add(unescape(match[1]));
  for (const match of text.matchAll(ANY)) {
    const value = unescape(match[1]);
    if (looksLikeText(value)) candidates.add(value);
  }
}

const dynamicPath = join(root, 'target', 'l10n-dynamic.json');
const dynamic = existsSync(dynamicPath) ? JSON.parse(readFileSync(dynamicPath, 'utf8')) : [];
for (const value of dynamic) exact.add(value);

const keys = [...exact].sort();
const soft = [...candidates].filter((value) => !exact.has(value)).sort();

const args = process.argv.slice(2);
const check = args.indexOf('--check');
if (check < 0) {
  process.stdout.write(JSON.stringify({ keys, candidates: soft }, null, 2) + '\n');
  process.exit(0);
}

const catalogPath = args[check + 1];
const catalog = JSON.parse(readFileSync(catalogPath, 'utf8'));
const missing = keys.filter((key) => !(key in catalog));
const softMissing = soft.filter((key) => !(key in catalog));
const known = new Set([...keys, ...soft]);
const stale = Object.keys(catalog).filter((key) => !known.has(key));
console.log(`${relative(root, catalogPath)}: ${keys.length - missing.length}/${keys.length} keys translated`);
for (const key of missing) console.log(`  missing: ${JSON.stringify(key)}`);
console.log(`${softMissing.length} candidate(s) without text (may not be shown)`);
if (stale.length) console.log(`${stale.length} entr${stale.length === 1 ? 'y' : 'ies'} match no key: ${stale.slice(0, 10).map((k) => JSON.stringify(k)).join(', ')}`);
process.exit(missing.length ? 1 : 0);
