// Reproducible per-plugin audit, with independent staging and immutable runs.
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {parseArgs} from 'node:util';
import {packFingerprint} from './evaluate.mjs';

const loog = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const script = name => path.join(loog, 'scripts', 'syntax-eval', name);
const {positionals: [phase], values: flags} = parseArgs({allowPositionals: true, options: {
  'work-root': {type: 'string'}, plugins: {type: 'string'}, language: {type: 'string'},
  binary: {type: 'string'}, 'cache-from': {type: 'string', multiple: true},
  'extra-packs': {type: 'string', multiple: true},
  completed: {type: 'string'}, 'batch-size': {type: 'string'}, json: {type: 'boolean'},
  trial: {type: 'string'}, output: {type: 'string'}, help: {type: 'boolean'},
}});
const phases = ['plan', 'init', 'prepare', 'baseline', 'probe', 'trial', 'finish', 'timing', 'apply'];
if (flags.help || !phase) {
  console.log(`node scripts/syntax-eval/plugin-workflow.mjs <${phases.join('|')}> --work-root DIRECTORY [--language NAME] [--plugins REPO] [--binary NATIVE_TEST] [--cache-from BUILD_DIR] [--extra-packs DIRECTORY] [--trial NUMBER] [--output DIRECTORY] [--completed LANG,LANG --batch-size N --json]`);
  process.exit(0);
}
if (!phases.includes(phase)) throw new Error(`unknown phase ${phase}`);
const work = path.resolve(flags['work-root'] ?? path.join(loog, '.tmp', 'plugin-workflow'));
const plugins = path.resolve(flags.plugins ?? path.join(loog, '..', 'loog-languages'));
const cache = path.join(work, 'cache');
const read = file => JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
const write = (file, value) => fs.writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
const sha = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const digest = value => createHash('sha256').update(JSON.stringify(value)).digest('hex');
const exists = fs.existsSync;
const mkdir = directory => fs.mkdirSync(directory, {recursive: true});
const environment = {...process.env, GIT_TERMINAL_PROMPT: '0', GCM_INTERACTIVE: 'Never'};

function run(program, args, cwd, log, env = environment) {
  const result = spawnSync(program, args, {cwd, env, encoding: 'utf8', windowsHide: true, maxBuffer: 64 * 1024 * 1024});
  const output = (result.stdout ?? '') + (result.stderr ?? '');
  if (log) fs.writeFileSync(log, output);
  if (result.error || result.status !== 0) {
    throw new Error(`${program} ${args.join(' ')} failed: ${result.error ?? result.status}\n${output.slice(-6000)}`);
  }
  return result.stdout ?? '';
}
const git = (repo, args) => run('git', args, repo).trim();
const node = (args, cwd, log) => run(process.execPath, args, cwd, log);

const builtin = new Set(fs.readdirSync(path.join(loog, 'src', 'domain', 'language', 'fallback'))
  .filter(file => file.endsWith('.json')).map(file => file.slice(0, -5)));
const inventory = fs.readdirSync(plugins, {withFileTypes: true})
  .filter(entry => entry.isDirectory() && /^loog\.lang\.[a-z0-9_-]+$/.test(entry.name))
  .map(({name: id}) => {
    const suffix = id.slice('loog.lang.'.length);
    const language = {bash: 'shell', make: 'makefile'}[suffix] ?? suffix;
    const spec = read(path.join(plugins, id, 'tree-sitter.json'));
    const grammar = spec.grammars.find(item => item.name === suffix)?.name ?? spec.grammars[0].name;
    return {id, language, grammar, gold: exists(path.join(loog, 'tests/syntax-eval/representative-annotations', `${language}.json`))};
  }).sort((a, b) => a.id.localeCompare(b.id, 'en'));
if (phase === 'plan') {
  const size = Number(flags['batch-size'] ?? 3);
  if (!Number.isSafeInteger(size) || size < 1) throw new Error('batch size must be a positive integer');
  const completed = new Set((flags.completed ?? '').split(',').map(name => name.trim()).filter(Boolean));
  const entries = inventory.map(item => {
    const lane = path.join(work, item.language);
    const state = exists(path.join(lane, 'state.json')) ? read(path.join(lane, 'state.json')) : null;
    const status = state?.applied || completed.has(item.language) || completed.has(item.id) || completed.has(item.id.slice('loog.lang.'.length)) ? 'completed' :
      state?.reviewed ? 'reviewed' : state?.prepared ? 'prepared' : item.gold ? 'gold-in-repo' : 'pending';
    return {...item, status};
  });
  const outstanding = entries.filter(item => item.status !== 'completed');
  const batches = [];
  for (let index = 0; index < outstanding.length; index += size) batches.push({batch: batches.length + 1, languages: outstanding.slice(index, index + size).map(item => item.language)});
  const noPlugin = [...builtin].filter(language => !inventory.some(item => item.language === language));
  if (flags.json) console.log(JSON.stringify({total: entries.length, remaining: outstanding.length, batchSize: size, plugins: entries, batches, noPlugin}, null, 2));
  else {
    for (const item of entries) console.log(`${item.id}\t${item.language}\t${item.grammar}\t${item.status}`);
    console.log(`Remaining ${outstanding.length} in ${batches.length} batch(es); next: ${batches[0]?.languages.join(', ') ?? 'none'}`);
    console.log('No plugin:', noPlugin.join(', '));
  }
  process.exit(0);
}

// Identical dependency locks can safely share a seed without sharing mutable
// node_modules. Folder-specific package names do not affect resolution.
function lockSignature(file) {
  const lock = read(file);
  delete lock.name;
  if (lock.packages?.['']) delete lock.packages[''].name;
  return digest(lock);
}

function verifiedArchive(file) {
  const match = /^([0-9a-f]{64})\.tar\.gz$/i.exec(path.basename(file));
  return match && sha(file).toLowerCase() === match[1].toLowerCase();
}

function collectArchives(build) {
  const archiveCache = path.join(cache, 'archives');
  mkdir(archiveCache);
  for (const directory of [path.join(build, '.work'), path.join(build, '.work', 'downloads')]) {
    if (!exists(directory)) continue;
    for (const entry of fs.readdirSync(directory, {withFileTypes: true})) {
      if (!entry.isFile() || !/^[0-9a-f]{64}\.tar\.gz$/i.test(entry.name)) continue;
      const source = path.join(directory, entry.name);
      const target = path.join(archiveCache, entry.name);
      if (exists(target) || !verifiedArchive(source)) continue;
      // All publishers of a SHA-addressed entry have the same verified bytes.
      const temporary = `${target}.${process.pid}.tmp`;
      fs.copyFileSync(source, temporary);
      try { fs.renameSync(temporary, target); }
      catch (error) {
        if (!exists(target) || !verifiedArchive(target)) throw error;
        fs.unlinkSync(temporary);
      }
    }
  }
}

function seedArchives(build) {
  const source = fs.readFileSync(path.join(build, 'build.mjs'), 'utf8');
  const hashes = [...new Set(source.match(/\b[0-9a-f]{64}\b/g) ?? [])];
  const directories = [path.join(build, '.work'), path.join(build, '.work', 'downloads')];
  for (const hash of hashes) {
    const file = path.join(cache, 'archives', `${hash}.tar.gz`);
    if (!exists(file) || !verifiedArchive(file)) continue;
    for (const directory of directories) {
      mkdir(directory);
      const target = path.join(directory, path.basename(file));
      if (!exists(target)) fs.copyFileSync(file, target);
    }
  }
}

function seedDependencies(build) {
  const signature = lockSignature(path.join(build, 'package-lock.json'));
  const marker = path.join(build, '.dependencies-sha');
  if (exists(marker) && fs.readFileSync(marker, 'utf8') === signature && exists(path.join(build, 'node_modules'))) return;
  const seed = path.join(cache, 'dependencies', signature);
  if (exists(path.join(seed, 'node_modules')) && !exists(path.join(build, 'node_modules'))) {
    fs.cpSync(path.join(seed, 'node_modules'), path.join(build, 'node_modules'), {recursive: true});
  } else {
    const npm = path.join(path.dirname(process.execPath), 'node_modules', 'npm', 'bin', 'npm-cli.js');
    const args = ['ci', '--no-audit', '--no-fund'];
    if (exists(npm)) node([npm, ...args], build, path.join(path.dirname(build), `${path.basename(build)}-npm.log`));
    else run(process.platform === 'win32' ? 'cmd.exe' : 'npm', process.platform === 'win32' ? ['/d', '/s', '/c', 'npm ci --no-audit --no-fund'] : args, build);
  }
  fs.writeFileSync(marker, signature);
}

if (phase === 'init') {
  mkdir(cache);
  mkdir(path.join(work, 'runtime'));
  for (const seed of flags['cache-from'] ?? []) {
    const directory = path.resolve(seed);
    const lock = path.join(directory, 'package-lock.json');
    if (exists(lock) && exists(path.join(directory, 'node_modules'))) {
      const target = path.join(cache, 'dependencies', lockSignature(lock));
      if (!exists(target)) {
        mkdir(target);
        fs.cpSync(path.join(directory, 'node_modules'), path.join(target, 'node_modules'), {recursive: true});
      }
    }
    collectArchives(directory);
  }
  let executable = flags.binary && path.resolve(flags.binary);
  if (!executable) {
    const output = run('cargo', ['test', '--locked', '--offline', '-p', 'loog', '--bin', 'Loog', '--no-run', '--message-format=json'], loog, path.join(work, 'runner-build.log'));
    const artifacts = output.split('\n').flatMap(line => {
      try { return [JSON.parse(line)]; } catch { return []; }
    });
    executable = artifacts.findLast(item => item.reason === 'compiler-artifact' && item.target?.name === 'Loog' && item.profile?.test && item.executable)?.executable;
    if (!executable) throw new Error('native test binary was not found in cargo output');
  }
  const hash = sha(executable);
  const binary = path.join(work, 'runtime', `Loog-test-${hash.slice(0, 12)}${process.platform === 'win32' ? '.exe' : ''}`);
  if (!exists(binary)) fs.copyFileSync(executable, binary);
  if (sha(binary) !== hash) throw new Error('native runner copy is corrupt');
  write(path.join(work, 'runner.json'), {binary, sha256: hash, commit: git(loog, ['rev-parse', 'HEAD'])});
  console.log(`Shared runner: ${binary}`);
  process.exit(0);
}

const item = inventory.find(entry => entry.language === flags.language || entry.id === `loog.lang.${flags.language}`);
if (!item || !builtin.has(item.language)) throw new Error(`unknown plugin language: ${flags.language}`);
const lane = path.join(work, item.language);
const baselineBuild = path.join(lane, 'b');
const candidateBuild = path.join(lane, 'c');
const baseline = path.join(lane, 'baseline');
const extraPacks = path.join(lane, 'extra-packs');
const stateFile = path.join(lane, 'state.json');
mkdir(lane);
const state = exists(stateFile) ? read(stateFile) : {id: item.id, language: item.language, grammar: item.grammar,
  pluginCommit: git(plugins, ['rev-parse', 'HEAD']), pluginTree: git(plugins, ['rev-parse', `HEAD:${item.id}`])};
if (state.id !== item.id || state.grammar !== item.grammar) throw new Error('lane identity mismatch');
const save = () => write(stateFile, state);
const ignored = new Set(['.git', '.work', 'dist', 'node_modules', '.dependencies-sha']);
function sourceEntries(directory) {
  const entries = [];
  function walk(dir) {
    for (const entry of fs.readdirSync(dir, {withFileTypes: true}).sort((a, b) => a.name.localeCompare(b.name))) {
      if (ignored.has(entry.name)) continue;
      const file = path.join(dir, entry.name);
      if (entry.isDirectory()) walk(file);
      else if (entry.isFile()) entries.push({path: path.relative(directory, file).split(path.sep).join('/'), sha256: sha(file)});
      else throw new Error(`unsupported source entry ${file}`);
    }
  }
  walk(directory);
  return entries;
}
function snapshot(source, target) {
  mkdir(target);
  for (const entry of sourceEntries(source)) {
    const destination = path.join(target, entry.path);
    mkdir(path.dirname(destination));
    fs.copyFileSync(path.join(source, entry.path), destination);
  }
}
function archiveSource(directory) {
  mkdir(directory);
  const file = path.join(lane, 'source.tar');
  // Preserve Git-object line endings. Windows checkout conversion corrupts
  // upstream-source patches that must be applied to LF grammar archives.
  run('git', ['-c', 'core.autocrlf=false', 'archive', '--format=tar', `--output=${file}`, `${state.pluginCommit}:${item.id}`], plugins);
  run('tar', ['-xf', file, '-C', directory], lane);
}

function prepareExtras() {
  if (!flags['extra-packs']?.length) return;
  mkdir(extraPacks);
  for (const input of flags['extra-packs']) {
    const directory = path.resolve(input);
    const packages = exists(path.join(directory, 'manifest.json')) ? [directory] : fs.readdirSync(directory, {withFileTypes: true})
      .filter(entry => entry.isDirectory()).map(entry => path.join(directory, entry.name))
      .filter(folder => exists(path.join(folder, 'manifest.json')));
    for (const source of packages) {
      const manifest = read(path.join(source, 'manifest.json'));
      if (manifest.id === item.id) throw new Error('the primary plugin cannot be an extra package');
      if (!/^loog\.lang\.[a-z0-9_-]+$/.test(manifest.id) || !exists(path.join(source, 'tree-sitter.json'))) throw new Error(`invalid extra package ${source}`);
      const target = path.join(extraPacks, manifest.id);
      if (exists(target)) {
        if (packFingerprint(source).sha256 !== packFingerprint(target).sha256) throw new Error(`conflicting frozen extra package ${manifest.id}`);
      } else fs.cpSync(source, target, {recursive: true});
    }
  }
  state.extraPacksSha256 = packFingerprint(extraPacks).sha256;
}

function copyFrozenExtras(packs) {
  if (!state.extraPacksSha256) return;
  if (packFingerprint(extraPacks).sha256 !== state.extraPacksSha256) throw new Error('frozen dependency packages changed');
  for (const name of fs.readdirSync(extraPacks)) {
    const destination = path.join(packs, name);
    if (exists(destination) && packFingerprint(destination).sha256 !== packFingerprint(path.join(extraPacks, name)).sha256) {
      throw new Error(`conflicting installed dependency ${name}`);
    }
    fs.cpSync(path.join(extraPacks, name), destination, {recursive: true});
  }
}

function packageFingerprint(packs) {
  const fingerprint = packFingerprint(packs);
  return {packSha256: fingerprint.sha256,
    wasm: Object.fromEntries(fingerprint.files.filter(file => file.path.endsWith('.wasm')).map(file => [file.path, file.sha256]))};
}

function prepareCaseGrammars() {
  const manifest = read(path.join(loog, 'tests/syntax-eval/representative/manifest.json'));
  const grammarSpec = read(path.join(baselineBuild, 'tree-sitter.json')).grammars;
  const overrides = {};
  for (const file of manifest.files.filter(entry => entry.language === item.language)) {
    const name = path.basename(file.path).toLowerCase();
    const matches = grammarSpec.flatMap(grammar => (grammar['file-types'] ?? []).map(type => ({grammar: grammar.name, type: type.toLowerCase()})))
      .filter(entry => name === entry.type || name.endsWith(`.${entry.type}`))
      .sort((a, b) => b.type.length - a.type.length);
    if (matches[0] && matches[0].grammar !== item.grammar) overrides[file.id] = matches[0].grammar;
  }
  write(path.join(lane, 'case-grammars.json'), overrides);
}

function build(buildDirectory, output) {
  mkdir(output);
  seedArchives(buildDirectory);
  seedDependencies(buildDirectory);
  node(['--test', 'scripts/register.test.mjs'], buildDirectory, path.join(output, 'register.log'));
  node(['build.mjs'], buildDirectory, path.join(output, 'build.log'));
  collectArchives(buildDirectory);
  const manifest = read(path.join(buildDirectory, 'manifest.json'));
  const archive = path.join(buildDirectory, 'dist', `${manifest.id}-${manifest.version}-any.loogext`);
  if (!exists(archive)) throw new Error(`expected built archive ${archive}`);
  const entries = run('tar', ['-tf', archive], buildDirectory).trim().split(/\r?\n/);
  for (const entry of entries) {
    if ((entry !== item.id && !entry.startsWith(`${item.id}/`)) || entry.includes('\\') || entry.split('/').includes('..')) throw new Error(`unsafe package entry ${entry}`);
  }
  const packageFile = path.join(output, path.basename(archive));
  fs.copyFileSync(archive, packageFile);
  const packs = path.join(output, 'packs');
  mkdir(packs);
  run('tar', ['-xf', packageFile, '-C', packs], buildDirectory);
  const extracted = path.join(packs, item.id);
  if (read(path.join(extracted, 'manifest.json')).id !== item.id || !exists(path.join(extracted, 'tree-sitter.json'))) throw new Error('built package is not the requested extension');
  copyFrozenExtras(packs);
  const result = {archive: path.basename(packageFile), archiveSha256: sha(packageFile), grammar: item.grammar,
    ...packageFingerprint(packs)};
  write(path.join(output, 'package.json'), result);
  console.log(`Built ${item.id}: ${result.archiveSha256}`);
  return result;
}

if (phase === 'prepare') {
  if (state.prepared) {
    const built = read(path.join(baseline, 'package.json'));
    if (sha(path.join(baseline, built.archive)) !== built.archiveSha256) throw new Error('baseline archive changed');
    if (flags['extra-packs']?.length) {
      if (state.extraPacksSha256 || state.requestSha256 || exists(path.join(baseline, 'audit', 'request.json'))) {
        throw new Error('extra packages must be frozen before the first baseline measurement');
      }
      prepareExtras();
      const packs = path.join(baseline, 'packs');
      copyFrozenExtras(packs);
      write(path.join(baseline, 'package.json'), {...built, ...packageFingerprint(packs)});
      save();
      console.log(`Frozen dependency packages for prebuilt ${item.id}`);
    }
    console.log(`Already prepared ${item.id}`);
    process.exit(0);
  }
  save();
  archiveSource(baselineBuild);
  archiveSource(candidateBuild);
  prepareExtras();
  prepareCaseGrammars();
  build(baselineBuild, baseline);
  // The candidate has the same lock as its original source. Copy the already
  // verified dependencies directly; lanes never mutate each other's caches.
  if (!exists(path.join(candidateBuild, 'node_modules'))) fs.cpSync(path.join(baselineBuild, 'node_modules'), path.join(candidateBuild, 'node_modules'), {recursive: true});
  fs.writeFileSync(path.join(candidateBuild, '.dependencies-sha'), lockSignature(path.join(candidateBuild, 'package-lock.json')));
  state.prepared = true;
  state.baselineSourceSha256 = digest(sourceEntries(baselineBuild));
  save();
  console.log(`Edit candidate source only in ${candidateBuild}`);
  process.exit(0);
}
if (!state.prepared) throw new Error('run prepare first');
const runner = read(path.join(work, 'runner.json'));
if (!exists(runner.binary) || sha(runner.binary) !== runner.sha256) throw new Error('shared runner is missing or changed');
if (runner.commit !== git(loog, ['rev-parse', 'HEAD'])) throw new Error('Loog HEAD changed; initialize a runner for the new batch');
const goldArgs = ['--annotations', path.join(lane, 'annotations.json'), '--rich', path.join(lane, 'rich.json')];
if (exists(path.join(lane, 'case-grammars.json'))) goldArgs.push('--case-grammars', path.join(lane, 'case-grammars.json'));
function audit(directory, compare) {
  const args = [script('language-audit.mjs'), ...goldArgs, '--grammar', item.grammar, '--packs', path.join(directory, 'packs'),
    '--out', path.join(directory, 'audit'), '--binary', runner.binary, '--offline'];
  if (compare) args.push('--compare', path.join(baseline, 'audit', 'summary.json'));
  const output = node(args, loog, path.join(directory, 'audit.log'));
  console.log(output.trim());
  return read(path.join(directory, 'audit', 'summary.json'));
}

if (phase === 'baseline') {
  if (digest(sourceEntries(baselineBuild)) !== state.baselineSourceSha256) throw new Error('baseline source changed');
  const summary = audit(baseline, false);
  state.requestSha256 = summary.requestSha256;
  save();
  process.exit(0);
}
if (!state.requestSha256) throw new Error('freeze independent annotations with baseline first');
const trials = path.join(lane, 'trials');
mkdir(trials);
function nextRun(directory) {
  mkdir(directory);
  return String(Math.max(0, ...fs.readdirSync(directory).filter(name => /^\d+$/.test(name)).map(Number)) + 1).padStart(3, '0');
}
if (phase === 'probe') {
  // A query-only probe skips rebuilding the parser. It cannot be finalized or
  // applied: the release-shaped archive must still be built and measured.
  const reference = state.latest ? path.join(trials, state.latest) : baseline;
  const source = state.latest ? path.join(reference, 'source') : baselineBuild;
  const previous = new Map(sourceEntries(source).map(entry => [entry.path, entry.sha256]));
  const candidate = new Map(sourceEntries(candidateBuild).map(entry => [entry.path, entry.sha256]));
  const changed = [...new Set([...previous.keys(), ...candidate.keys()])].filter(file => previous.get(file) !== candidate.get(file));
  const referencePack = path.join(reference, 'packs', item.id);
  if (changed.some(file => !file.endsWith('.scm') || !previous.has(file) || !candidate.has(file) ||
      !exists(path.join(referencePack, file)) || sha(path.join(referencePack, file)) !== previous.get(file))) {
    throw new Error('probe supports only direct edits to already packaged query files; use trial for other source changes');
  }
  const id = nextRun(path.join(lane, 'probes'));
  const directory = path.join(lane, 'probes', id);
  mkdir(directory);
  fs.cpSync(path.join(reference, 'packs'), path.join(directory, 'packs'), {recursive: true});
  for (const file of changed) fs.copyFileSync(path.join(candidateBuild, file), path.join(directory, 'packs', item.id, file));
  const summary = audit(directory, true);
  write(path.join(directory, 'result.json'), {probe: true, reference, changed, exact: summary.modes.plugin.all.exact,
    units: summary.modes.plugin.all.units, fixed: summary.comparison.fixed.length, regressed: summary.comparison.regressed.length,
    structuralErrors: summary.modes.plugin.structuralErrors.length});
  state.lastProbe = id;
  save();
  console.log(`Completed query probe ${id}; build a trial before integration`);
  process.exit(0);
}
if (phase === 'trial') {
  const id = nextRun(trials);
  const directory = path.join(trials, id);
  mkdir(directory);
  const before = sourceEntries(candidateBuild);
  build(candidateBuild, directory);
  if (digest(sourceEntries(candidateBuild)) !== digest(before)) throw new Error('the build modified candidate source files');
  snapshot(candidateBuild, path.join(directory, 'source'));
  write(path.join(directory, 'source-files.json'), before);
  const summary = audit(directory, true);
  if (summary.requestSha256 !== state.requestSha256) throw new Error('baseline request changed');
  write(path.join(directory, 'result.json'), {exact: summary.modes.plugin.all.exact, units: summary.modes.plugin.all.units,
    fixed: summary.comparison.fixed.length, regressed: summary.comparison.regressed.length,
    structuralErrors: summary.modes.plugin.structuralErrors.length});
  state.latest = id;
  save();
  console.log(`Completed trial ${id}`);
  process.exit(0);
}

const chosen = flags.trial ?? state.latest;
if (!chosen || !/^\d+$/.test(chosen)) throw new Error('choose a measured trial');
const trial = path.join(trials, chosen);
const before = read(path.join(baseline, 'audit', 'summary.json'));
const after = read(path.join(trial, 'audit', 'summary.json'));
const built = read(path.join(trial, 'package.json'));
const original = read(path.join(baseline, 'package.json'));
const sourceFiles = read(path.join(trial, 'source-files.json'));
if (after.requestSha256 !== before.requestSha256 || after.requestSha256 !== state.requestSha256 ||
    before.metadata.binarySha256 !== runner.sha256 || after.metadata.binarySha256 !== runner.sha256 ||
    sha(path.join(trial, built.archive)) !== built.archiveSha256 || sha(path.join(baseline, original.archive)) !== original.archiveSha256 ||
    packFingerprint(path.join(trial, 'packs')).sha256 !== after.metadata.packs.sha256 ||
    packFingerprint(path.join(baseline, 'packs')).sha256 !== before.metadata.packs.sha256 ||
    digest(sourceEntries(path.join(trial, 'source'))) !== digest(sourceFiles)) {
  throw new Error('measured candidate identity changed');
}
const originalRaw = read(path.join(baseline, 'audit', 'measurements.json'));
const candidateRaw = read(path.join(trial, 'audit', 'measurements.json'));
if (originalRaw.cases.length !== candidateRaw.cases.length || originalRaw.cases.some((record, index) =>
  record.id !== candidateRaw.cases[index].id || digest(record.fallback.spans) !== digest(candidateRaw.cases[index].fallback.spans))) {
  throw new Error('fallback measurement changed on the same source and runner');
}
const result = read(path.join(trial, 'result.json'));

if (phase === 'timing') {
  const measurements = {before: [], after: []};
  for (let iteration = 1; iteration <= 3; iteration++) {
    for (const [key, directory] of [['before', baseline], ['after', trial]]) {
      const file = path.join(trial, `timing-${key}-${iteration}.json`);
      run(runner.binary, ['app::syntax_evaluation::export', '--ignored', '--exact', '--test-threads=1'], loog, null,
        {...environment, LOOG_SYNTAX_EVAL_INPUT: path.join(baseline, 'audit', 'request.json'), LOOG_SYNTAX_EVAL_OUTPUT: file,
          LOOG_SYNTAX_EVAL_PACKS: path.join(directory, 'packs')});
      measurements[key].push(read(file).cases.map(record => ({id: record.id, elapsedMs: record.plugin.elapsed_ms})));
    }
  }
  const timing = Object.fromEntries(Object.entries(measurements).map(([key, runs]) => [key, runs[0].map((record, index) => {
    const samples = runs.map(run => run[index].elapsedMs);
    return {id: record.id, samples, median: [...samples].sort((a, b) => a - b)[1]};
  })]));
  write(path.join(trial, 'timing.json'), timing);
  console.log(`Timing saved: ${path.join(trial, 'timing.json')}`);
  process.exit(0);
}

if (phase === 'finish') {
  const output = path.resolve(flags.output ?? path.join(lane, 'review', chosen));
  mkdir(output);
  mkdir(path.join(output, 'data'));
  for (const directory of [baseline, trial]) {
    const auditDir = path.join(directory, 'audit');
    const visual = path.join(auditDir, 'visual-review');
    if (!exists(path.join(visual, 'visual-data.json'))) node([script('visual-audit.mjs'), '--run-dir', auditDir, '--out', visual, '--binary', runner.binary, '--offline'], loog, path.join(directory, 'visual.log'));
    const review = read(path.join(visual, 'visual-data.json'));
    if (review.metadata.requestSha256 !== state.requestSha256 || review.metadata.packs.sha256 !== read(path.join(auditDir, 'measurements.json')).metadata.packs.sha256) throw new Error('visual review is from a different measurement');
  }
  node([script('compare-visuals.mjs'), path.join(baseline, 'audit', 'visual-review'), path.join(trial, 'audit', 'visual-review'), output], loog);
  for (const [key, directory] of [['before', baseline], ['after', trial]]) {
    for (const file of ['summary.json', 'measurements.json']) fs.copyFileSync(path.join(directory, 'audit', file), path.join(output, 'data', `${key}-${file}`));
  }
  fs.copyFileSync(path.join(trial, 'audit', 'request.json'), path.join(output, 'data', 'request.json'));
  for (const name of ['annotations.json', 'rich.json']) fs.copyFileSync(path.join(lane, name), path.join(output, 'data', name));
  if (exists(path.join(lane, 'extra-pack-selection.json'))) fs.copyFileSync(path.join(lane, 'extra-pack-selection.json'), path.join(output, 'data', 'extra-pack-selection.json'));
  const candidateName = built.archive.replace(/-any\.loogext$/, '-local-candidate.loogext');
  fs.copyFileSync(path.join(trial, built.archive), path.join(output, candidateName));
  fs.copyFileSync(path.join(trial, 'package.json'), path.join(output, 'data', 'build-package.json'));
  fs.copyFileSync(path.join(trial, 'source-files.json'), path.join(output, 'data', 'candidate-source-files.json'));
  const timing = exists(path.join(trial, 'timing.json')) ? read(path.join(trial, 'timing.json')) : null;
  if (timing) fs.copyFileSync(path.join(trial, 'timing.json'), path.join(output, 'data', 'timing.json'));
  const percent = n => `${(n * 100).toFixed(2)}%`;
  const groups = ['focused', 'representative', 'rich', 'all'];
  const labels = {focused: '聚焦样例', representative: '完整代码', rich: '复杂示例', all: '合计'};
  const request = read(path.join(trial, 'audit', 'request.json'));
  const lines = [`# ${item.id} 语法高亮审计`, '', `源码插件基线 ${state.pluginCommit}，Loog ${runner.commit}，固定原生测试程序 ${runner.sha256}。`, '',
    '| 范围 | 标注数 | 兜底命中率 | 原版命中率 | 最终命中率 |', '|---|---:|---:|---:|---:|',
    ...groups.map(group => `| ${labels[group]} | ${after.modes.plugin[group].units} | ${percent(before.modes.fallback[group].exactAccuracy)} | ${percent(before.modes.plugin[group].exactAccuracy)} | ${percent(after.modes.plugin[group].exactAccuracy)} |`), '',
    '| 总体指标 | 原版插件 | 最终插件 |', '|---|---:|---:|',
    `| 角色 F1 | ${percent(before.modes.plugin.all.classification.f1)} | ${percent(after.modes.plugin.all.classification.f1)} |`,
    `| 字符命中率 | ${percent(before.modes.plugin.all.characterAccuracy)} | ${percent(after.modes.plugin.all.characterAccuracy)} |`,
    `| 普通文本负例误染 | ${before.modes.plugin.all.negativeWrong}/${before.modes.plugin.all.negative} | ${after.modes.plugin.all.negativeWrong}/${after.modes.plugin.all.negative} |`, '',
    `修复 ${result.fixed} 处，新增错误 ${result.regressed} 处，范围结构错误 ${result.structuralErrors} 处。`, '',
    '## 源码场景', '', '| 样例 | 行数 | 标注数 | 原版命中 | 最终命中 |', '|---|---:|---:|---:|---:|',
    ...request.cases.map(item => {
      const old = before.modes.plugin.cases.find(entry => entry.id === item.id).score;
      const updated = after.modes.plugin.cases.find(entry => entry.id === item.id).score;
      const lineCount = item.source.split('\n').length - Number(item.source.endsWith('\n'));
      return `| ${item.id} | ${lineCount} | ${item.annotations.length} | ${old.exact} | ${updated.exact} |`;
    }), '',
    '## 分角色 F1', '', '| 角色 | 原版 | 最终 |', '|---|---:|---:|',
    ...Object.entries(after.modes.plugin.all.classification.roles).filter(([role, score]) => score.f1 !== null || before.modes.plugin.all.classification.roles[role].f1 !== null)
      .map(([role, score]) => `| ${role} | ${before.modes.plugin.all.classification.roles[role].f1 === null ? '—' : percent(before.modes.plugin.all.classification.roles[role].f1)} | ${score.f1 === null ? '—' : percent(score.f1)} |`), '',
    '## 剩余错误', '', ...Object.entries(after.modes.plugin.errors.reduce((counts, error) => {
      const role = error.expected ?? 'plain'; counts[role] = (counts[role] ?? 0) + 1; return counts;
    }, Object.create(null))).map(([role, count]) => `- ${role}：${count} 处`), '',
    '## 视觉和数据', '', '- [三方视觉对照](index.html)', '- [原版完整评分](data/before-summary.json)', '- [候选完整评分](data/after-summary.json)',
    `- [实际本地候选包](${candidateName}) SHA-256 \`${built.archiveSha256}\`。`,
    ...(exists(path.join(lane, 'extra-pack-selection.json')) ? ['- [冻结的嵌入语法依赖包](data/extra-pack-selection.json)。'] : []), '',
    ...(timing ? ['## 原生整文件耗时', '', '| 样例 | 原版中位数 ms | 最终中位数 ms |', '|---|---:|---:|',
      ...timing.before.map(item => `| ${item.id} | ${item.median.toFixed(2)} | ${timing.after.find(entry => entry.id === item.id).median.toFixed(2)} |`), '',
      '[三次独立整文件测量](data/timing.json)。探针包含查询编译，增量编辑器延迟需独立测量。'] : ['并行试测的原始耗时已记录。单独的顺序重复计时可以由 timing 阶段生成。']), '',
    ...(exists(path.join(lane, 'review-notes.md')) ? [fs.readFileSync(path.join(lane, 'review-notes.md'), 'utf8')] : [])];
  fs.writeFileSync(path.join(output, 'report.md'), `${lines.join('\n')}\n`);
  state.reviewed = chosen;
  save();
  console.log(`Review ready: ${output}`);
  process.exit(0);
}

if (phase === 'apply') {
  if (state.reviewed !== chosen) throw new Error('finish a reviewed trial first');
  const tree = git(plugins, ['rev-parse', `HEAD:${item.id}`]);
  if (tree !== state.pluginTree || git(plugins, ['status', '--porcelain', '--', item.id])) throw new Error('target plugin changed since the baseline; review the conflict');
  const target = path.join(plugins, item.id);
  const originals = new Map(sourceEntries(baselineBuild).map(entry => [entry.path, entry.sha256]));
  const updates = new Map(sourceFiles.map(entry => [entry.path, entry.sha256]));
  for (const [name, hash] of updates) {
    if (originals.get(name) === hash) continue;
    const destination = path.resolve(target, name);
    if (!destination.startsWith(`${target}${path.sep}`)) throw new Error('invalid candidate source path');
    mkdir(path.dirname(destination));
    fs.copyFileSync(path.join(trial, 'source', name), destination);
  }
  for (const name of originals.keys()) {
    if (updates.has(name)) continue;
    const destination = path.resolve(target, name);
    if (!destination.startsWith(`${target}${path.sep}`)) throw new Error('invalid removed source path');
    fs.unlinkSync(destination);
  }
  state.applied = chosen;
  save();
  console.log(`Applied only ${item.id}; no commit or publish performed.`);
}
