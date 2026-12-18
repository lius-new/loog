// Common source loading, byte-range conversion and independent annotation IO.
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {fileURLToPath} from 'node:url';
import {loadRepresentativeCorpus} from './representative.mjs';
import {ROLES} from './score.mjs';

const defaultLoog = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const digest = source => createHash('sha256').update(source).digest('hex');

export function loadGoldSources(language, loog = defaultLoog) {
  const root = path.join(loog, 'tests/syntax-eval/representative');
  const representative = loadRepresentativeCorpus(root, {languages: [language]}).cases;
  const source = fs.readFileSync(path.join(loog, 'src/ui/syntax_samples', `${language}.sample`), 'utf8').replace(/\r\n/g, '\n');
  return {representative, rich: {id: 'rich', language, kind: 'rich', source}};
}

// Language-specific semantic classification is supplied independently by the
// caller. Indices are JS source character offsets, e.g. RegExp match.index.
export function goldCase({id, source}, annotations) {
  const boundaries = new Map([[0, 0]]);
  let charOffset = 0;
  let byteOffset = 0;
  for (const character of source) {
    charOffset += character.length;
    byteOffset += Buffer.byteLength(character);
    boundaries.set(charOffset, byteOffset);
  }
  let previousEnd = 0;
  const labels = [...annotations].sort((a, b) => a.start - b.start || a.end - b.end).map(({start, end, role}) => {
    if (start < previousEnd || end <= start || !boundaries.has(start) || !boundaries.has(end) ||
        (role !== null && !ROLES.includes(role))) throw new Error(`${id}: invalid annotation [${start}, ${end}) ${role}`);
    previousEnd = end;
    return {start: boundaries.get(start), end: boundaries.get(end), role, text: source.slice(start, end)};
  });
  if (!labels.length) throw new Error(`${id}: empty independent annotation set`);
  return {id, sourceSha256: digest(source), annotations: labels};
}

export function saveGold(language, directory, classify, loog = defaultLoog) {
  const {representative, rich} = loadGoldSources(language, loog);
  const classifyCase = item => goldCase(item, classify(item.source, item.id, item));
  const documents = [['annotations.json', representative.map(classifyCase)], ['rich.json', [classifyCase(rich)]]];
  fs.mkdirSync(directory, {recursive: true});
  for (const [name, cases] of documents) {
    fs.writeFileSync(path.join(directory, name), `${JSON.stringify({schemaVersion: 1, language, cases}, null, 2)}\n`);
  }
  return documents.flatMap(([, cases]) => cases.map(item => ({id: item.id, annotations: item.annotations.length})));
}
