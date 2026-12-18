import {createHash} from 'node:crypto';
import {mkdirSync, readFileSync, readdirSync, writeFileSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {parseArgs} from 'node:util';

const {values: options} = parseArgs({options: {
  loog: {type: 'string'}, annotations: {type: 'string'}, rich: {type: 'string'}, grammar: {type: 'string'},
  'case-grammars': {type: 'string'},
  packs: {type: 'string'}, out: {type: 'string'}, compare: {type: 'string'}, binary: {type: 'string'},
  visual: {type: 'boolean'}, offline: {type: 'boolean'}, release: {type: 'boolean'}, help: {type: 'boolean'},
}});
if (options.help) {
  console.log('node scripts/syntax-eval/language-audit.mjs --annotations FILE --grammar NAME --packs DIRECTORY --out DIRECTORY [--rich FILE] [--case-grammars MAP.json] [--compare SUMMARY.json] [--binary NATIVE_TEST] [--visual] [--offline] [--release]');
  process.exit(0);
}
options.loog ??= path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
for (const required of ['loog', 'annotations', 'grammar', 'packs', 'out']) {
  if (!options[required]) throw new Error(`missing --${required}`);
  if (required !== 'grammar') options[required] = path.resolve(options[required]);
}
if (options.binary) options.binary = path.resolve(options.binary);
const load = name => import(pathToFileURL(path.join(options.loog, 'scripts', 'syntax-eval', name)));
const {command, nativeTest, packFingerprint} = await load('evaluate.mjs');
const {loadRepresentativeCorpus} = await load('representative.mjs');
const {compileCase, scoreCase, summarize, mergeScores, ROLES, inspectSpans} = await load('score.mjs');
const {createVisualReview} = await load('visual-audit.mjs');
const readJson = file => JSON.parse(readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
const writeJson = (file, value) => writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
const hash = value => createHash('sha256').update(value).digest('hex');
const labels = readJson(options.annotations);
if (labels.schemaVersion !== 1 || !Array.isArray(labels.cases)) throw new Error('invalid annotation schema');
const {language} = labels;
const grammar = options.grammar;
const tests = path.join(options.loog, 'tests', 'syntax-eval');
const corpus = loadRepresentativeCorpus(path.join(tests, 'representative'), {languages: [language], grammars: {[language]: grammar}});
const byId = new Map(labels.cases.map(item => [item.id, item]));
if (byId.size !== labels.cases.length || byId.size !== corpus.cases.length) throw new Error('incomplete or duplicate representative labels');
function attachAnnotations(item, label) {
  if (!label || label.sourceSha256 !== hash(item.source) || !label.annotations.length) throw new Error(`unmatched labels: ${item.id}`);
  const bytes = Buffer.from(item.source);
  const boundaries = new Set([bytes.length, ...inspectSpans(item.source, []).points.map(point => point.start)]);
  let previous = 0;
  for (const {start, end, text, role} of label.annotations) {
    if (start < previous || end <= start || !boundaries.has(start) || !boundaries.has(end) ||
        bytes.subarray(start, end).toString() !== text || (role !== null && !ROLES.includes(role))) {
      throw new Error(`invalid annotation in ${item.id}: ${JSON.stringify({start, end, text, role})}`);
    }
    previous = end;
  }
  item.annotations = label.annotations;
}
for (const item of corpus.cases) attachAnnotations(item, byId.get(item.id));
const goldDir = path.join(tests, 'gold');
const gold = readdirSync(goldDir).filter(file => file.endsWith('.json')).flatMap(file => readJson(path.join(goldDir, file)))
  .filter(group => group.language === language);
if (gold.length !== 1) throw new Error(`missing or duplicate focused corpus for ${language}`);
const focused = gold[0].cases.map(item => compileCase(language, item, grammar));
const additional = [];
let richLabels;
if (options.rich) {
  richLabels = readJson(options.rich);
  if (richLabels.schemaVersion !== 1 || richLabels.language !== language || richLabels.cases.length !== 1 ||
      richLabels.cases[0].id !== 'rich') throw new Error('invalid rich sample annotations');
  const source = readFileSync(path.join(options.loog, 'src', 'ui', 'syntax_samples', `${language}.sample`), 'utf8').replace(/\r\n/g, '\n');
  const item = {language, id: 'rich', kind: 'rich', source, grammar};
  attachAnnotations(item, richLabels.cases[0]);
  additional.push(item);
}
const request = {cases: [...focused, ...corpus.cases, ...additional]};
if (options['case-grammars']) {
  for (const [id, grammarName] of Object.entries(readJson(options['case-grammars']))) {
    const item = request.cases.find(caseItem => caseItem.id === id);
    if (!item || typeof grammarName !== 'string' || !/^[A-Za-z0-9_.+-]+$/.test(grammarName)) throw new Error(`invalid case grammar: ${id}`);
    item.grammar = grammarName;
  }
}
const requestPath = path.join(options.out, 'request.json');
const rawPath = path.join(options.out, 'measurements.json');
mkdirSync(options.out, {recursive: true});
writeJson(requestPath, request);
nativeTest('app::syntax_evaluation::export', options, {LOOG_SYNTAX_EVAL_INPUT: requestPath,
  LOOG_SYNTAX_EVAL_OUTPUT: rawPath, LOOG_SYNTAX_EVAL_PACKS: options.packs});
const raw = readJson(rawPath);
raw.requestSha256 = hash(JSON.stringify(request));
raw.metadata = {measuredAt: new Date().toISOString(), commit: command('git', ['rev-parse', 'HEAD'], process.env, true),
  rustc: command('rustc', ['-V'], process.env, true), platform: os.platform(), arch: os.arch(), cpu: os.cpus()[0]?.model,
  profile: options.release ? 'release' : 'dev (loog opt-level 2)', corpusSha256: corpus.corpusSha256,
  annotationSha256: hash(JSON.stringify(labels)), ...(richLabels ? {richAnnotationSha256: hash(JSON.stringify(richLabels))} : {}),
  packs: packFingerprint(options.packs),
  ...(options.binary ? {binarySha256: hash(readFileSync(options.binary))} : {})};
if (raw.schema_version !== 1 || raw.cases.length !== request.cases.length) throw new Error('invalid or incomplete measurements');
writeJson(rawPath, raw);
const records = new Map(raw.cases.map(record => [record.id, record]));
const modes = {};
for (const engine of ['fallback', 'plugin']) {
  const cases = request.cases.map(item => {
    const record = records.get(item.id);
    const result = record?.[engine];
    if (!result || (engine === 'plugin' && result.status !== 'ok')) throw new Error(`${item.id}: ${JSON.stringify(result)}`);
    const detail = scoreCase(item, result.spans);
    return {id: item.id, kind: item.kind, ...detail,
      ...(engine === 'plugin' ? {elapsedMs: result.elapsed_ms} : {stability: result.stability, invalidWindows: result.invalid_windows})};
  });
  const groupScore = group => summarize(mergeScores(group.map(item => item.score)));
  modes[engine] = {all: groupScore(cases), focused: groupScore(cases.filter(item => !['representative', 'rich'].includes(item.kind))),
    representative: groupScore(cases.filter(item => item.kind === 'representative')),
    ...(additional.length ? {rich: groupScore(cases.filter(item => item.kind === 'rich'))} : {}),
    cases: cases.map(item => ({...item, score: summarize(item.score)})),
    errors: cases.flatMap(item => item.errors), structuralErrors: cases.flatMap(item => item.structuralErrors.map(error => ({case: item.id, ...error})))};
}
const summary = {language, grammar, requestSha256: raw.requestSha256, metadata: raw.metadata, modes};
if (options.compare) {
  const previous = readJson(options.compare);
  if (previous.requestSha256 !== summary.requestSha256) throw new Error('cannot compare differing requests');
  if (previous.metadata.binarySha256 !== raw.metadata.binarySha256) throw new Error('cannot compare different native test binaries');
  const key = error => `${error.case}:${error.start}:${error.end}`;
  const oldErrors = new Map(previous.modes.plugin.errors.map(item => [key(item), item]));
  const newErrors = new Map(modes.plugin.errors.map(item => [key(item), item]));
  summary.comparison = {fixed: [...oldErrors.values()].filter(item => !newErrors.has(key(item))),
    regressed: [...newErrors.values()].filter(item => !oldErrors.has(key(item))),
    remaining: [...newErrors.values()].filter(item => oldErrors.has(key(item)))};
}
writeJson(path.join(options.out, 'summary.json'), summary);
for (const [engine, mode] of Object.entries(modes)) for (const group of ['focused', 'representative', 'rich', 'all']) {
  const score = mode[group];
  if (!score) continue;
  console.log(`${engine} ${group}: ${score.exact}/${score.units} exact; F1 ${score.classification.f1.toFixed(4)}; char ${(score.characterAccuracy * 100).toFixed(2)}%`);
}
if (summary.comparison) console.log(`Fixed ${summary.comparison.fixed.length}; regressed ${summary.comparison.regressed.length}; remaining ${summary.comparison.remaining.length}`);
if (options.visual) {
  summary.visualReview = createVisualReview({runDir: options.out, out: path.join(options.out, 'visual-review'),
    offline: options.offline, release: options.release, binary: options.binary});
  writeJson(path.join(options.out, 'summary.json'), summary);
}
