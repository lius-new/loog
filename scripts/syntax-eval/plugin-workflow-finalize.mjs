// Coordinator-only acceptance of reviewed, isolated worker candidates.
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {parseArgs} from 'node:util';

const here = path.dirname(fileURLToPath(import.meta.url));
const {values: flags, positionals: selections} = parseArgs({allowPositionals: true, options: {
  'work-root': {type: 'string'}, output: {type: 'string'}, loog: {type: 'string'}, plugins: {type: 'string'}, 'defer-timing': {type: 'boolean'},
}});
if (!flags['work-root'] || !flags.output || !selections.length) {
  throw new Error('Usage: node plugin-workflow-finalize.mjs --work-root WORK --output REPORTS [--loog REPO] [--plugins REPO] [--defer-timing] language:trial ...');
}
const loog = path.resolve(flags.loog ?? path.join(here, '../..'));
const plugins = path.resolve(flags.plugins ?? path.join(loog, '../loog-languages'));
const workflow = path.join(loog, 'scripts/syntax-eval/plugin-workflow.mjs');
const work = path.resolve(flags['work-root']);
const output = path.resolve(flags.output);
const gold = path.join(loog, 'tests/syntax-eval/representative-annotations');
const read = file => JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
const sha = file => createHash('sha256').update(fs.readFileSync(file)).digest('hex');
const exists = fs.existsSync;
// Integrated annotation sets are stored without indentation; compare their content, not their layout.
const compact = file => `${JSON.stringify(read(file))}\n`;
const canonical = file => createHash('sha256').update(compact(file)).digest('hex');

function copySupplementalData(source, destination) {
  if (!exists(source)) return;
  fs.mkdirSync(destination, {recursive: true});
  for (const entry of fs.readdirSync(source, {withFileTypes: true})) {
    const from = path.join(source, entry.name);
    const to = path.join(destination, entry.name);
    if (entry.isDirectory()) copySupplementalData(from, to);
    else if (entry.isFile()) {
      if (!exists(to)) fs.copyFileSync(from, to, fs.constants.COPYFILE_EXCL);
    } else throw new Error(`Unsupported supplemental review entry ${from}`);
  }
}

function phase(name, job, extra = []) {
  const result = spawnSync(process.execPath, [workflow, name, '--work-root', work, '--plugins', plugins,
    '--language', job.language, '--trial', job.trial, ...extra], {cwd: loog, stdio: 'inherit', windowsHide: true});
  if (result.error || result.status !== 0) throw new Error(`${job.language} ${name} failed: ${result.error ?? result.status}`);
}

function candidate(selection) {
  const [language, trial] = selection.split(':');
  if (!/^[a-z0-9_-]+$/.test(language) || !/^\d+$/.test(trial) || selection !== `${language}:${trial}`) {
    throw new Error(`Invalid acceptance selection: ${selection}`);
  }
  const lane = path.join(work, language);
  const stateFile = path.join(lane, 'state.json');
  const state = read(stateFile);
  if (state.language !== language || state.reviewed !== trial || (state.applied && state.applied !== trial)) {
    throw new Error(`${language} has no matching reviewed trial`);
  }
  const directory = path.join(lane, 'trials', trial);
  const result = read(path.join(directory, 'result.json'));
  if (result.regressed || result.structuralErrors) throw new Error(`${language}:${trial} has new annotation or structural errors`);
  const pairs = [['annotations.json', `${language}.json`], ['rich.json', `${language}-rich.json`]].map(([name, target]) => ({
    source: path.join(lane, name), destination: path.join(gold, target),
  }));
  for (const {source, destination} of pairs) {
    if (!exists(source)) throw new Error(`Missing frozen annotation set: ${source}`);
    if (exists(destination) && canonical(source) !== canonical(destination)) throw new Error(`Conflicting annotation set: ${destination}`);
  }
  const built = read(path.join(directory, 'package.json'));
  const archive = path.join(directory, built.archive);
  if (sha(archive) !== built.archiveSha256) throw new Error(`Candidate archive changed: ${archive}`);
  return {language, trial, stateFile, state, directory, pairs, built, result, report: path.join(output, language)};
}

function verifyReview(job) {
  const candidateName = job.built.archive.replace(/-any\.loogext$/, '-local-candidate.loogext');
  if (sha(path.join(job.report, candidateName)) !== job.built.archiveSha256) throw new Error(`${job.language} exported package mismatch`);
  const before = read(path.join(job.report, 'data/before-summary.json'));
  const after = read(path.join(job.report, 'data/after-summary.json'));
  if (before.requestSha256 !== after.requestSha256 || after.requestSha256 !== job.state.requestSha256 ||
    after.modes.plugin.all.exact !== job.result.exact || after.modes.plugin.all.units !== job.result.units ||
    before.modes.plugin.all.exact + job.result.fixed !== job.result.exact) {
    throw new Error(`${job.language} exported scores do not match selected trial`);
  }
  const raw = read(path.join(job.report, 'data/request.json'));
  const imageDir = path.join(job.report, 'images');
  for (const item of raw.cases) {
    for (const panel of ['fallback', 'before', 'after']) for (const theme of ['aura-dark', 'aura-light']) {
      const file = path.join(imageDir, `${item.id}-${panel}-${theme}.png`);
      if (!exists(file) || fs.statSync(file).size < 100) throw new Error(`Missing render ${file}`);
    }
  }
  if (!exists(path.join(job.report, 'index.html')) || !exists(path.join(job.report, 'report.md'))) throw new Error('incomplete report');
  const timingFile = path.join(job.report, 'data/timing.json');
  const timingComplete = exists(path.join(job.directory, 'timing.json'));
  if (timingComplete) {
    const timing = read(timingFile);
    for (const panel of ['before', 'after']) {
      if (timing[panel].length !== raw.cases.length || timing[panel].some(record => record.samples.length !== 3)) throw new Error('incomplete repeated timing');
    }
  } else if (!flags['defer-timing'] || exists(timingFile)) {
    throw new Error('missing or inconsistent repeated timing');
  }
  return {language: job.language, trial: job.trial, before: before.modes.plugin.all.exact, after: after.modes.plugin.all.exact,
    units: job.result.units, fixed: job.result.fixed, regressed: job.result.regressed, structuralErrors: job.result.structuralErrors,
    candidateSha256: job.built.archiveSha256, images: raw.cases.length * 6, timingComplete};
}

const jobs = selections.map(candidate);
if (new Set(jobs.map(job => job.language)).size !== jobs.length) throw new Error('duplicate accepted language');
fs.mkdirSync(output, {recursive: true});

// All selections must have completed the independent visual review. Run
// missing timing probes serially while workers are idle, or explicitly defer
// them until the next quiet window and re-finalize the same selected trials.
for (const job of jobs) {
  if (!flags['defer-timing'] && !exists(path.join(job.directory, 'timing.json'))) phase('timing', job);
  phase('finish', job, ['--output', job.report]);
  // Keep independently reviewed language-specific measurements (for example
  // Diff line semantics or Elixir additional edge cases) with the exported
  // report. Existing standard artifacts were generated by finish above.
  const workerData = path.join(work, job.language, 'review', job.trial, 'data');
  copySupplementalData(workerData, path.join(job.report, 'data'));
  const receipt = verifyReview(job);
  if (!job.state.applied) phase('apply', job);
  if (read(job.stateFile).applied !== job.trial) throw new Error(`${job.language} was not applied`);
  for (const {source, destination} of job.pairs) {
    if (!exists(destination)) fs.writeFileSync(destination, compact(source), {flag: 'wx'});
    if (canonical(source) !== canonical(destination)) throw new Error(`Annotation integration mismatch: ${destination}`);
  }
  fs.writeFileSync(path.join(job.report, 'data', 'acceptance.json'), `${JSON.stringify(receipt, null, 2)}\n`);
  console.log(`Accepted ${job.language}:${job.trial}: ${receipt.before} → ${receipt.after}/${receipt.units}; ${receipt.images} images; timing ${receipt.timingComplete ? 'complete' : 'queued'}`);
}
