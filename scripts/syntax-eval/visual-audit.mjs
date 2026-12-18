// Produce a spatial, role-by-role review of genuine offscreen syntax images.
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {existsSync, mkdirSync, readFileSync, writeFileSync} from 'node:fs';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {inspectSpans} from './score.mjs';
import {buildMarks} from './visual-marks.mjs';
import {writeViewer} from './visual-viewer.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const THEMES = ['aura-dark', 'aura-light'];
const readJson = file => JSON.parse(readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
const writeJson = (file, value) => writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
const hash = value => createHash('sha256').update(JSON.stringify(value)).digest('hex');
const id = item => `${item.language}/${item.id}`;

function parseOptions(args) {
  const options = {runDir: path.join(root, '.tmp', 'syntax-eval'), themes: THEMES};
  for (let i = 0; i < args.length; i++) {
    const flag = args[i];
    if (['--run-dir', '--out', '--binary'].includes(flag) && args[i + 1] && !args[i + 1].startsWith('--')) {
      const property = {'--run-dir': 'runDir', '--out': 'out', '--binary': 'binary'}[flag];
      options[property] = path.resolve(args[++i]);
    } else if (['--themes', '--languages'].includes(flag) && args[i + 1] && !args[i + 1].startsWith('--')) {
      options[flag.slice(2)] = [...new Set(args[++i].split(',').map(value => value.trim()).filter(Boolean))];
    } else if (['--offline', '--release', '--gold-only', '--rich-only', '--help'].includes(flag)) {
      options[flag.slice(2)] = true;
    } else throw new Error(`unknown option or missing value: ${flag}`);
  }
  if (options['gold-only'] && options['rich-only']) throw new Error('choose --gold-only or --rich-only');
  options.out ??= path.join(options.runDir, 'visual-review');
  return options;
}

function panel(source, observed, fallback) {
  if (!observed) {
    if (fallback) throw new Error('missing measured fallback spans');
    return {status: 'unavailable', reason: 'No plugin was measured for this case'};
  }
  if (!fallback && observed.status !== 'ok') {
    return {status: observed.status === 'unavailable' ? 'unavailable' : 'error', ...(observed.grammar ? {grammar: observed.grammar} : {}),
      ...(observed.reason ? {reason: observed.reason} : {}), ...(observed.error ? {error: observed.error} : {})};
  }
  if (!Array.isArray(observed.spans)) {
    if (fallback) throw new Error('missing observed syntax spans');
    return {status: 'error', grammar: observed.grammar, error: 'Plugin did not return syntax spans'};
  }
  const checked = inspectSpans(source, observed.spans);
  if (checked.structuralErrors.length) {
    const reason = `Cannot render invalid spans: ${JSON.stringify(checked.structuralErrors[0])}`;
    if (fallback) throw new Error(reason);
    return {status: 'error', grammar: observed.grammar, error: reason};
  }
  return {status: 'ok', ...(observed.grammar ? {grammar: observed.grammar} : {}), spans: observed.spans};
}

function inputFor(options) {
  const request = readJson(path.join(options.runDir, 'request.json'));
  const raw = readJson(path.join(options.runDir, 'measurements.json'));
  if (raw.requestSha256 !== hash(request) || !raw.metadata || raw.schema_version !== 1) {
    throw new Error('request.json and measurements.json are not the same verified evaluation run');
  }
  const records = new Map(raw.cases.map(item => [id(item), item]));
  if (records.size !== request.cases.length || raw.cases.length !== request.cases.length) {
    throw new Error('evaluation case measurements are incomplete or duplicated');
  }
  const themes = [...new Set(options.themes ?? THEMES)];
  if (!themes.length || themes.some(name => !THEMES.includes(name))) throw new Error('supported visual themes: aura-dark,aura-light');
  const languages = options.languages ? new Set(options.languages) : null;
  if (languages && [...languages].some(language => !request.cases.some(item => item.language === language))) throw new Error('unknown requested visual language');
  const cases = [];
  for (const item of request.cases) {
    if (item.kind === 'stress' || (languages && !languages.has(item.language)) ||
        (options['gold-only'] && !item.annotations.length) || (options['rich-only'] && item.kind !== 'rich')) continue;
    if (!/^[a-z0-9][a-z0-9_.-]*$/.test(item.id) || !/^[a-z0-9][a-z0-9_.-]*$/.test(item.language)) throw new Error(`unsafe case name ${id(item)}`);
    const measured = records.get(id(item));
    if (!measured || measured.kind !== item.kind) throw new Error(`missing or inconsistent measurement: ${id(item)}`);
    cases.push({language: item.language, id: item.id, kind: item.kind, source: item.source,
      annotations: item.annotations, fallback: panel(item.source, measured.fallback, true), plugin: panel(item.source, measured.plugin, false)});
  }
  if (!cases.length) throw new Error('no matching visual cases');
  return {schemaVersion: 1, themes, cases, metadata: {...raw.metadata, requestSha256: raw.requestSha256}};
}

function render(options, inputPath) {
  const env = {...process.env, LOOG_SYNTAX_VISUAL_INPUT: inputPath, LOOG_SYNTAX_VISUAL_OUTPUT: options.out};
  const test = 'app::syntax_visual_audit::export';
  const harness = [test, '--ignored', '--exact', '--nocapture', '--test-threads=1'];
  const program = options.binary ?? 'cargo';
  const args = options.binary ? harness : ['test', '--locked', ...(options.offline ? ['--offline'] : []),
    ...(options.release ? ['--release'] : []), '-p', 'loog', '--bin', 'Loog', test, '--', ...harness.slice(1)];
  const result = spawnSync(program, args, {cwd: root, env, stdio: 'inherit'});
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`native visual render failed (${result.status})`);
}

function imageFile(dir, relative, geometry) {
  if (!/^images\/[a-zA-Z0-9_.-]+\.png$/.test(relative)) throw new Error(`invalid visual image path ${relative}`);
  const file = path.join(dir, relative);
  const bytes = readFileSync(file);
  if (bytes.length < 24 || bytes.readUInt32BE(0) !== 0x89504e47 || bytes.readUInt32BE(4) !== 0x0d0a1a0a ||
      bytes.readUInt32BE(16) !== geometry.width || bytes.readUInt32BE(20) !== geometry.height) {
    throw new Error(`inconsistent PNG geometry: ${relative}`);
  }
  return file;
}

function verifyRendered(item, rendered, themes, dir) {
  const {geometry, panels} = rendered;
  if (!geometry || !Number.isInteger(geometry.width) || !Number.isInteger(geometry.height) ||
      geometry.width <= 0 || geometry.height <= 0 || !Array.isArray(geometry.lines)) throw new Error(`invalid geometry: ${id(item)}`);
  for (const engine of ['fallback', 'plugin']) {
    if (panels[engine]?.status !== item[engine].status) throw new Error(`panel status changed: ${id(item)} ${engine}`);
    if (panels[engine].status !== 'ok') continue;
    for (const theme of themes) imageFile(dir, panels[engine].images[theme], geometry);
  }
}

function xml(value) {
  return String(value).replaceAll('&', '&amp;').replaceAll('<', '&lt;').replaceAll('>', '&gt;').replaceAll('"', '&quot;').replaceAll("'", '&apos;');
}

function exampleCandidate(cases, language, preferredRole) {
  const semantic = new Set(['function', 'function.method', 'variable', 'variable.parameter', 'type', 'type.builtin', 'property', 'constant', 'constructor']);
  const candidates = [];
  for (const item of cases.filter(item => item.language === language && item.marks.gold.length)) {
    const groups = new Map();
    for (const mark of item.marks.gold) {
      if (!semantic.has(mark.role) || (preferredRole && mark.role !== preferredRole)) continue;
      if (!groups.has(mark.role)) groups.set(mark.role, []);
      groups.get(mark.role).push(mark);
    }
    for (const [role, marks] of groups) {
      if (marks.length < 2) continue;
      const differences = marks.filter(mark => mark.fallback?.match === false || mark.plugin?.match === false).length;
      candidates.push({item, role, marks, priority: Math.min(differences, 5) * 10 + marks.length});
    }
  }
  return candidates.sort((a, b) => b.priority - a.priority)[0];
}

function writeExample(dir, candidate, theme) {
  const {item, role, marks} = candidate;
  const geometry = item.geometry;
  const engines = ['fallback', 'plugin'].filter(engine => item.panels[engine]?.status === 'ok');
  const gap = 20;
  const margin = 14;
  const header = 86;
  const width = engines.length * geometry.width + (engines.length - 1) * gap + 2 * margin;
  const height = geometry.height + header + margin;
  const background = theme === 'aura-light' ? '#ecf1f6' : '#101b29';
  const foreground = theme === 'aura-light' ? '#182733' : '#f1f5f9';
  const stroke = theme === 'aura-light' ? '#006bb6' : '#5ce1ff';
  const error = theme === 'aura-light' ? '#c92644' : '#ff6b7e';
  const svg = [`<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">`,
    `<rect width="100%" height="100%" fill="${background}"/>`,
    `<text x="${margin}" y="30" font-family="sans-serif" font-size="19" font-weight="bold" fill="${foreground}">${xml(item.language)} · ${xml(item.id)} · ${xml(role)} (${marks.length})</text>`,
    `<text x="${margin}" y="52" font-family="sans-serif" font-size="13" fill="${foreground}">${xml('Solid = expected role · Dashed = different / missing role · Underlying colors unchanged')}</text>`];
  for (const [index, engine] of engines.entries()) {
    const left = margin + index * (geometry.width + gap);
    const panel = item.panels[engine];
    const name = engine === 'fallback' ? 'Built-in fallback' : `Plugin: ${panel.grammar ?? item.language}`;
    const matches = marks.filter(mark => mark[engine]?.match === true).length;
    svg.push(`<text x="${left}" y="74" font-family="sans-serif" font-size="15" font-weight="bold" fill="${foreground}">${xml(name)} · ${matches}/${marks.length} match</text>`);
    const bytes = readFileSync(imageFile(dir, panel.images[theme], geometry));
    svg.push(`<image x="${left}" y="${header}" width="${geometry.width}" height="${geometry.height}" href="data:image/png;base64,${bytes.toString('base64')}"/>`);
    for (const mark of marks) {
      const actual = mark[engine];
      const matching = actual?.match === true;
      const label = `${mark.text} · expected ${role} · ${engine}: ${actual?.roles?.map(value => value ?? 'plain').join(', ') ?? 'unavailable'}`;
      for (const rect of mark.rects) {
        svg.push(`<rect x="${left + rect.x - 2}" y="${header + rect.y + 1}" width="${Math.max(4, rect.width + 4)}" height="${Math.max(4, rect.height - 2)}" rx="${Math.min(8, rect.height / 3)}" fill="none" stroke="${matching ? stroke : error}" stroke-width="2.5"${matching ? '' : ' stroke-dasharray="6 4"'}><title>${xml(label)}</title></rect>`);
      }
    }
  }
  svg.push('</svg>');
  const relative = `examples/${item.language}--${item.id}--${role}--${theme}.svg`;
  writeFileSync(path.join(dir, relative), svg.join('\n'));
  return relative;
}

function examples(dir, cases, themes) {
  mkdirSync(path.join(dir, 'examples'), {recursive: true});
  const installed = [...new Set(cases.filter(item => item.panels.plugin?.status === 'ok').map(item => item.language))];
  const fallbackExample = cases.some(item => item.language === 'java') ? 'java' : cases[0].language;
  const languages = [...new Set([...installed, fallbackExample])];
  const result = [];
  for (const language of languages.slice(0, 8)) {
    const candidates = ['variable', 'variable.parameter', 'function', 'type']
      .map(role => exampleCandidate(cases, language, role)).filter(Boolean);
    if (!candidates.length) {
      const candidate = exampleCandidate(cases, language);
      if (candidate) candidates.push(candidate);
    }
    for (const candidate of candidates) result.push(writeExample(dir, candidate, themes[0]));
  }
  return result;
}

export function createVisualReview(options) {
  const config = {...options, out: path.resolve(options.out ?? path.join(options.runDir, 'visual-review'))};
  const input = inputFor(config);
  mkdirSync(config.out, {recursive: true});
  const inputPath = path.join(config.out, 'visual-input.json');
  writeJson(inputPath, input);
  render(config, inputPath);
  const rendered = readJson(path.join(config.out, 'render-manifest.json'));
  if (rendered.schemaVersion !== 1) throw new Error('unsupported visual render manifest');
  const records = new Map(rendered.cases.map(item => [id(item), item]));
  if (records.size !== input.cases.length || rendered.cases.length !== input.cases.length) throw new Error('native visual output is incomplete or duplicated');
  const cases = input.cases.map(item => {
    const result = records.get(id(item));
    if (!result) throw new Error(`missing rendered case ${id(item)}`);
    verifyRendered(item, result, input.themes, config.out);
    return {language: item.language, id: item.id, kind: item.kind, source: item.source, geometry: result.geometry,
      panels: result.panels, marks: buildMarks(item, result)};
  });
  const previewExamples = examples(config.out, cases, input.themes);
  const summary = {languages: new Set(cases.map(item => item.language)).size, cases: cases.length,
    pluginCases: cases.filter(item => item.panels.plugin?.status === 'ok').length,
    pluginLanguages: [...new Set(cases.filter(item => item.panels.plugin?.status === 'ok').map(item => item.language))],
    goldMarks: cases.reduce((sum, item) => sum + item.marks.gold.length, 0),
    observedMarks: cases.reduce((sum, item) => sum + item.marks.observed.length, 0),
    imageCount: cases.reduce((sum, item) => sum + Object.values(item.panels).reduce((count, panel) => count + Object.keys(panel.images ?? {}).length, 0), 0),
    examples: previewExamples};
  const data = {schemaVersion: 1, metadata: input.metadata, themes: input.themes, summary, cases};
  writeJson(path.join(config.out, 'visual-data.json'), data);
  writeViewer(config.out, data);
  if (!existsSync(path.join(config.out, 'index.html'))) throw new Error('missing visual review viewer');
  console.log(`Visual syntax review: ${path.join(config.out, 'index.html')} (${summary.imageCount} PNGs, ${summary.cases} cases)`);
  return summary;
}

if (process.argv[1] && pathToFileURL(path.resolve(process.argv[1])).href === import.meta.url) {
  const options = parseOptions(process.argv.slice(2));
  if (options.help) console.log('node scripts/syntax-eval/visual-audit.mjs --run-dir DIRECTORY [--out DIRECTORY] [--themes aura-dark,aura-light] [--languages go,python] [--gold-only|--rich-only] [--offline] [--release]');
  else createVisualReview(options);
}
