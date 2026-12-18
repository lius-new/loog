import {createHash} from 'node:crypto';
import {mkdirSync, readFileSync, readdirSync, realpathSync, writeFileSync} from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {command, nativeTest, packFingerprint} from './evaluate.mjs';
import {inspectSpans} from './score.mjs';
import {createVisualReview} from './visual-audit.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const defaultCorpus = path.join(root, 'tests', 'syntax-eval', 'representative');
const readJson = file => JSON.parse(readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
const writeJson = (file, value) => writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
const hash = source => createHash('sha256').update(source).digest('hex');
const portableSource = file => readFileSync(file, 'utf8').replace(/\r\n/g, '\n');
const sourceLines = source => source.split('\n').length - Number(source.endsWith('\n'));

function pathInCorpus(corpus, relative) {
  if (typeof relative !== 'string' || !relative || relative.includes('\\') || path.posix.isAbsolute(relative) ||
      relative.split('/').some(component => component === '' || component === '.' || component === '..')) {
    throw new Error(`invalid corpus path ${relative}`);
  }
  const target = realpathSync(path.join(corpus, relative));
  const inside = path.relative(corpus, target);
  if (inside === '..' || inside.startsWith(`..${path.sep}`) || path.isAbsolute(inside)) throw new Error(`corpus path escapes root: ${relative}`);
  return target;
}

function filesIn(directory, corpus) {
  return readdirSync(directory, {withFileTypes: true}).flatMap(entry => {
    const file = path.join(directory, entry.name);
    if (entry.isDirectory()) return filesIn(file, corpus);
    if (!entry.isFile()) throw new Error(`unsupported corpus entry: ${file}`);
    return [path.relative(corpus, file).split(path.sep).join('/')];
  });
}

export function loadRepresentativeCorpus(directory, options = {}) {
  const corpus = realpathSync(directory);
  const manifest = readJson(path.join(corpus, 'manifest.json'));
  if (manifest.schemaVersion !== 1 || !Array.isArray(manifest.files)) throw new Error('unsupported representative corpus manifest');
  const expectedLanguages = readdirSync(path.join(root, 'src', 'domain', 'language', 'fallback'))
    .filter(name => name.endsWith('.json')).map(name => name.slice(0, -5)).sort();
  const languages = [...new Set(manifest.files.map(entry => entry.language))].sort();
  if (JSON.stringify(languages) !== JSON.stringify(expectedLanguages)) throw new Error('representative corpus must cover every built-in language');
  const selected = options.languages ? new Set(options.languages) : new Set(languages);
  if (!selected.size || [...selected].some(language => !languages.includes(language))) throw new Error('unknown or empty representative language selection');
  const paths = new Set(['manifest.json', 'README.md']);
  const ids = new Set();
  const cases = [];
  const files = [];
  for (const entry of manifest.files) {
    const key = `${entry.language}/${entry.id}`;
    if (!/^[a-z0-9][a-z0-9-]*$/.test(entry.id) || ids.has(key) || paths.has(entry.path) ||
        !entry.path.startsWith(`${entry.language}/`) || !Array.isArray(entry.features) || !entry.features.length ||
        entry.features.some(feature => typeof feature !== 'string' || !feature.trim())) {
      throw new Error(`invalid or duplicated representative case: ${key}`);
    }
    ids.add(key);
    paths.add(entry.path);
    const source = portableSource(pathInCorpus(corpus, entry.path));
    const lines = sourceLines(source);
    if (!source.trim() || hash(source) !== entry.sha256 || lines !== entry.lines || Buffer.byteLength(source) !== entry.bytes ||
        source.split('\n').filter(line => line.trim()).length !== entry.nonBlankLines) {
      throw new Error(`representative source differs from its frozen manifest: ${entry.path}`);
    }
    if (!selected.has(entry.language)) continue;
    const grammar = options.grammars?.[entry.language];
    cases.push({language: entry.language, id: entry.id, kind: 'representative', source, annotations: [], ...(grammar ? {grammar} : {})});
    files.push(entry);
  }
  for (const entry of manifest.supportFiles ?? []) {
    if (paths.has(entry.path)) throw new Error(`duplicated support file ${entry.path}`);
    paths.add(entry.path);
    if (hash(portableSource(pathInCorpus(corpus, entry.path))) !== entry.sha256) throw new Error(`support file differs from its manifest: ${entry.path}`);
  }
  const unlisted = filesIn(corpus, corpus).filter(file => !paths.has(file));
  if (unlisted.length) throw new Error(`unlisted corpus files: ${unlisted.join(', ')}`);
  return {cases, files, languages: [...selected].sort(), corpusSha256: hash(JSON.stringify(files))};
}

function parseOptions(args) {
  const options = {corpus: defaultCorpus, out: path.join(root, '.tmp', 'syntax-eval-representative')};
  for (let i = 0; i < args.length; i++) {
    const flag = args[i];
    if (['--out', '--corpus', '--packs', '--grammars'].includes(flag) && args[i + 1] && !args[i + 1].startsWith('--')) options[flag.slice(2)] = path.resolve(args[++i]);
    else if (flag === '--languages' && args[i + 1] && !args[i + 1].startsWith('--')) options.languages = [...new Set(args[++i].split(',').map(name => name.trim()).filter(Boolean))];
    else if (['--measure', '--visual', '--offline', '--release', '--help'].includes(flag)) options[flag.slice(2)] = true;
    else throw new Error(`unknown option: ${flag}`);
  }
  if (options.grammars && !options.packs) throw new Error('--grammars requires --packs');
  if (options.visual) options.measure = true;
  return options;
}

function summaryFor(corpus) {
  const languages = corpus.languages.map(language => {
    const files = corpus.files.filter(file => file.language === language);
    return {language, files: files.length, lines: files.reduce((sum, file) => sum + file.lines, 0),
      nonBlankLines: files.reduce((sum, file) => sum + file.nonBlankLines, 0),
      features: [...new Set(files.flatMap(file => file.features))].sort()};
  });
  return {schemaVersion: 1, corpusSha256: corpus.corpusSha256, files: corpus.files.length,
    lines: languages.reduce((sum, item) => sum + item.lines, 0), languages};
}

function measurementSummary(corpus, raw) {
  const cases = new Map(raw.cases.map(record => [`${record.language}/${record.id}`, record]));
  if (raw.cases.length !== corpus.cases.length || cases.size !== corpus.cases.length) throw new Error('native representative case measurements are incomplete or duplicated');
  return corpus.cases.map(item => {
    const record = cases.get(`${item.language}/${item.id}`);
    if (!record || record.kind !== 'representative') throw new Error(`missing representative measurement ${item.language}/${item.id}`);
    const fallback = inspectSpans(item.source, record.fallback.spans);
    const plugin = record.plugin?.status === 'ok' ? inspectSpans(item.source, record.plugin.spans) : null;
    return {language: item.language, id: item.id,
      fallback: {colored: fallback.colored, visible: fallback.visible, structuralErrors: fallback.structuralErrors,
        stability: record.fallback.stability},
      ...(record.plugin ? {plugin: {status: record.plugin.status, grammar: record.plugin.grammar,
        ...(plugin ? {colored: plugin.colored, visible: plugin.visible, structuralErrors: plugin.structuralErrors, elapsedMs: record.plugin.elapsed_ms} :
          {reason: record.plugin.reason ?? record.plugin.error})}} : {})};
  });
}

function main() {
  const options = parseOptions(process.argv.slice(2));
  if (options.help) {
    console.log('node scripts/syntax-eval/representative.mjs [--languages go,python] [--out DIRECTORY] [--measure] [--visual] [--offline] [--release] [--packs DIRECTORY] [--grammars MAP.json]');
    return;
  }
  const corpus = loadRepresentativeCorpus(options.corpus, {...options, grammars: options.grammars ? readJson(options.grammars) : {}});
  mkdirSync(options.out, {recursive: true});
  const request = {cases: corpus.cases};
  const requestPath = path.join(options.out, 'request.json');
  const measurementPath = path.join(options.out, 'measurements.json');
  const summary = summaryFor(corpus);
  writeJson(requestPath, request);
  writeJson(path.join(options.out, 'corpus-summary.json'), summary);
  if (options.measure) {
    nativeTest('app::syntax_evaluation::export', options, {LOOG_SYNTAX_EVAL_INPUT: requestPath,
      LOOG_SYNTAX_EVAL_OUTPUT: measurementPath, LOOG_SYNTAX_EVAL_PACKS: options.packs});
    const raw = readJson(measurementPath);
    if (raw.schema_version !== 1) throw new Error('unsupported native representative measurement schema');
    raw.requestSha256 = hash(JSON.stringify(request));
    raw.metadata = {measuredAt: new Date().toISOString(), commit: command('git', ['rev-parse', 'HEAD'], process.env, true),
      rustc: command('rustc', ['-V'], process.env, true), profile: options.release ? 'release' : 'dev (loog opt-level 2)',
      platform: os.platform(), arch: os.arch(), cpu: os.cpus()[0]?.model, logicalCpus: os.cpus().length,
      corpusSha256: corpus.corpusSha256, ...(options.packs ? {packs: packFingerprint(options.packs)} : {})};
    summary.measurements = measurementSummary(corpus, raw);
    writeJson(measurementPath, raw);
    if (options.visual) summary.visualReview = createVisualReview({runDir: options.out,
      out: path.join(options.out, 'visual-review'), offline: options.offline, release: options.release});
    writeJson(path.join(options.out, 'corpus-summary.json'), summary);
  }
  console.log(`Representative corpus: ${summary.languages.length} languages, ${summary.files} full source files, ${summary.lines} lines`);
}

if (process.argv[1] && pathToFileURL(path.resolve(process.argv[1])).href === import.meta.url) main();
