import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {copyFileSync, existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync} from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {fileURLToPath, pathToFileURL} from 'node:url';
import {compileCase, distribution, emptyScore, inspectSpans, measureTheme, mergeScores, ROLES, scoreCase, summarize} from './score.mjs';
import {createVisualReview} from './visual-audit.mjs';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const readJson = file => JSON.parse(readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
const writeJson = (file, value) => writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
const hash = value => createHash('sha256').update(JSON.stringify(value)).digest('hex');
const percent = value => value === null || value === undefined ? '—' : `${(value * 100).toFixed(2)}%`;
const milliseconds = value => value === null || value === undefined ? '—' : value.toFixed(3);

function options(args) {
  const result = {out: path.join(root, '.tmp', 'syntax-eval')};
  const valued = new Set(['out', 'packs', 'grammars', 'raw', 'compare']);
  for (let i = 0; i < args.length; i++) {
    const key = args[i].replace(/^--/, '');
    if (valued.has(key) && args[i + 1] && !args[i + 1].startsWith('--')) result[key] = path.resolve(args[++i]);
    else if (['render', 'visual', 'offline', 'release', 'help'].includes(key)) result[key] = true;
    else throw new Error(`unknown option or missing value: ${args[i]}`);
  }
  if (result.grammars && !result.packs) throw new Error('--grammars requires --packs');
  return result;
}

export function command(program, args, env = process.env, capture = false) {
  const result = spawnSync(program, args, {cwd: root, env, encoding: 'utf8', stdio: capture ? 'pipe' : 'inherit'});
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`${program} failed (${result.status}): ${result.stderr ?? ''}`);
  return result.stdout?.trim();
}

export function packFingerprint(directory) {
  const files = [];
  function visit(folder) {
    for (const entry of readdirSync(folder, {withFileTypes: true}).sort((a, b) => a.name.localeCompare(b.name, 'en'))) {
      const file = path.join(folder, entry.name);
      if (entry.isDirectory() && !['.git', 'node_modules', 'target'].includes(entry.name)) visit(file);
      else if (entry.isFile() && /\.(?:json|scm|wasm)$/i.test(entry.name)) {
        files.push({path: path.relative(directory, file).split(path.sep).join('/'), sha256: createHash('sha256').update(readFileSync(file)).digest('hex')});
      }
    }
  }
  visit(directory);
  return {sha256: hash(files), files};
}

function longLineFixture(source) {
  const pattern = `${source.split('\n').find(line => line.trim())?.trim() || 'value'} `;
  let line = '';
  while (Buffer.byteLength(line) + Buffer.byteLength(pattern) <= 4096) line += pattern;
  line += ' '.repeat(4096 - Buffer.byteLength(line));
  return `${line}\n${line} \n`;
}

function loadCorpus(grammarOverrides) {
  const directory = path.join(root, 'tests', 'syntax-eval', 'gold');
  const groups = readdirSync(directory).filter(name => name.endsWith('.json')).sort().flatMap(name => readJson(path.join(directory, name)));
  const names = readdirSync(path.join(root, 'src', 'domain', 'language', 'fallback')).filter(name => name.endsWith('.json')).map(name => name.slice(0, -5)).sort();
  const observed = groups.map(group => group.language).sort();
  if (JSON.stringify(names) !== JSON.stringify(observed)) throw new Error('gold corpus must list every built-in language exactly once');
  const cases = [];
  for (const group of groups.sort((a, b) => a.language.localeCompare(b.language, 'en'))) {
    const {language} = group;
    const ids = new Set();
    if (!Array.isArray(group.cases) || group.cases.length < 2) throw new Error(`${language}: at least two independent gold samples required`);
    for (const item of group.cases) {
      if (['rich', 'long-line'].includes(item.id) || ids.has(item.id)) throw new Error(`${language}: reserved or duplicate case ${item.id}`);
      ids.add(item.id);
      cases.push(compileCase(language, item, grammarOverrides[language]));
    }
    const richPath = path.join(root, 'src', 'ui', 'syntax_samples', `${language}.sample`);
    // Preserve the repository contents on every platform, independent of Git's checkout line endings.
    const source = readFileSync(richPath, 'utf8').replace(/\r\n/g, '\n');
    cases.push({language, id: 'rich', kind: 'rich', source, annotations: [], ...(grammarOverrides[language] ? {grammar: grammarOverrides[language]} : {})});
    cases.push({language, id: 'long-line', kind: 'stress', source: longLineFixture(source), annotations: [], ...(grammarOverrides[language] ? {grammar: grammarOverrides[language]} : {})});
  }
  return cases;
}

function stabilitySummary(records) {
  const scenarios = {};
  for (const record of records) {
    for (const [name, result] of Object.entries(record.fallback.stability)) {
      const total = scenarios[name] ??= {windows: 0, mismatches: 0};
      total.windows += result.windows;
      total.mismatches += result.mismatches.length;
    }
  }
  for (const value of Object.values(scenarios)) value.consistency = (value.windows - value.mismatches) / value.windows;
  return scenarios;
}

function performanceSummary(record) {
  return record.performance.map(item => ({targetBytes: item.target_bytes, actualBytes: item.actual_bytes, lines: item.lines,
    viewportLines: item.viewport_lines, cold: distribution(item.cold_ms), warm: distribution(item.warm_ms), far: distribution(item.cold_far_ms)}));
}

function evaluateMode(cases, records, engine) {
  const languages = [];
  const allScores = [];
  const errors = [];
  const structuralErrors = [];
  const caseDetails = [];
  const stabilityErrors = [];
  const byKind = {};
  for (const language of new Set(cases.map(item => item.language))) {
    const group = cases.filter(item => item.language === language);
    const groupRecords = group.map(item => records.get(`${language}/${item.id}`));
    const scores = [];
    const failures = [];
    let rich;
    let stress;
    for (const [index, item] of group.entries()) {
      const record = groupRecords[index];
      const result = record[engine];
      if (!result || (engine === 'plugin' && result.status !== 'ok')) {
        failures.push({case: item.id, status: result?.status ?? 'unavailable', reason: result?.error ?? result?.reason});
        continue;
      }
      if (item.kind === 'stress') {
        const inspection = inspectSpans(item.source, result.spans);
        const byLine = [1, 2].map(line => {
          const points = inspection.points.filter(point => point.line === line && !['\r', '\n'].includes(point.char));
          return {line, bytes: points.reduce((sum, point) => sum + point.end - point.start, 0), colored: points.filter(point => point.role !== null).length};
        });
        stress = {lines: byLine, structuralErrorCount: inspection.structuralErrors.length};
        for (const error of inspection.structuralErrors) structuralErrors.push({language, case: item.id, ...error});
      } else if (item.kind === 'rich') {
        const inspection = inspectSpans(item.source, result.spans);
        rich = {lines: item.source.split('\n').length - Number(item.source.endsWith('\n')),
          bytes: Buffer.byteLength(item.source), visible: inspection.visible, colored: inspection.colored,
          coloredRatio: inspection.coloredRatio, structuralErrorCount: inspection.structuralErrors.length};
        for (const error of inspection.structuralErrors) structuralErrors.push({language, case: item.id, ...error});
      } else {
        const detail = scoreCase(item, result.spans);
        scores.push(detail.score);
        allScores.push(detail.score);
        (byKind[item.kind] ??= []).push(detail.score);
        errors.push(...detail.errors);
        for (const error of detail.structuralErrors) structuralErrors.push({language, case: item.id, ...error});
        caseDetails.push({language, id: item.id, kind: item.kind, summary: summarize(detail.score), coverage: detail.coverage,
          ...(engine === 'plugin' ? {grammar: result.grammar, elapsedMs: result.elapsed_ms} : {})});
      }
      if (engine === 'fallback') {
        for (const line of result.invalid_windows) structuralErrors.push({language, case: item.id, reason: 'invalid line tiling', line: line + 1});
        for (const [scenario, check] of Object.entries(result.stability)) {
          if (check.mismatches.length) stabilityErrors.push({language, case: item.id, scenario, windowIndices: check.mismatches});
        }
      }
    }
    const summary = summarize(scores.length ? mergeScores(scores) : emptyScore());
    const expectedGoldCases = group.filter(item => item.annotations.length).length;
    const complete = scores.length === expectedGoldCases && !!rich && !!stress;
    const richRecord = groupRecords.find(record => record.kind === 'rich');
    languages.push({language, complete, goldCases: scores.length, expectedGoldCases, score: summary,
      rich, stress, failures,
      ...(engine === 'fallback' ? {stability: stabilitySummary(groupRecords), performance: performanceSummary(richRecord)} : {})});
  }
  const completeLanguages = languages.filter(item => item.complete);
  const macroLanguages = completeLanguages.filter(item => item.score.classification.f1 !== null);
  const totals = summarize(mergeScores(allScores));
  const totalsByKind = Object.fromEntries(Object.entries(byKind).map(([kind, scores]) => [kind, summarize(mergeScores(scores))]));
  const mode = {languageCount: languages.length, completeLanguages: completeLanguages.length, totals,
    macroLanguageF1: macroLanguages.length ? macroLanguages.reduce((sum, item) => sum + item.score.classification.f1, 0) / macroLanguages.length : null,
    byKind: totalsByKind, structuralErrorCount: structuralErrors.length,
    stabilityErrorCount: engine === 'fallback' ? stabilityErrors.length : null, languages};
  if (engine === 'fallback') mode.stability = stabilitySummary([...records.values()]);
  return {mode, errors, structuralErrors, stabilityErrors, caseDetails};
}

export function nativeTest(name, config, env) {
  const harness = ['--ignored', '--exact', '--nocapture', '--test-threads=1'];
  const args = config.binary ? [name, ...harness] :
    ['test', '--locked', ...(config.offline ? ['--offline'] : []), ...(config.release ? ['--release'] : []),
      '-p', 'loog', '--bin', 'Loog', name, '--', ...harness];
  const environment = {...process.env, ...env};
  for (const [key, value] of Object.entries(env)) if (value === undefined) delete environment[key];
  command(config.binary ?? 'cargo', args, environment);
}

function renders(config) {
  const output = path.join(config.out, 'renders');
  const themeInput = path.join(config.out, 'render-themes');
  mkdirSync(output, {recursive: true});
  mkdirSync(themeInput, {recursive: true});
  copyFileSync(path.join(root, 'tests', 'fixtures', 'extensions', 'loog.aura', 'themes', 'aura-light.json'), path.join(themeInput, 'aura-light.json'));
  nativeTest('app::syntax_sheet::syntax_palette_sheets', config,
    {LOOG_SHEET_OUT: output, LOOG_SHEET_BUILTIN: 'all', LOOG_SHEET_THEMES: themeInput,
      LOOG_SHEET_PACKS: undefined, LOOG_SHEET_SAMPLES: undefined, LOOG_SHEET_ROLES: undefined, LOOG_SHEET_DIR: undefined});
  const images = readdirSync(output).filter(name => name.endsWith('.png')).sort();
  if (images.length !== 2 * (readdirSync(path.join(root, 'src', 'ui', 'syntax_samples')).filter(name => name.endsWith('.sample')).length + 1)) {
    throw new Error(`unexpected number of rendered files: ${images.length}`);
  }
  return images;
}

function modeMarkdown(name, summary) {
  const totals = summary.totals;
  const lines = [`## ${name}`, '',
    `- 完整语言 ${summary.completeLanguages}/${summary.languageCount}，独立标注 ${totals.units} 个（${totals.negative} 个明确普通文本负例）。`,
    `- 标注完全命中率 ${percent(totals.exactAccuracy)}；精确率 ${percent(totals.classification.precision)}；召回率 ${percent(totals.classification.recall)}；F1 ${percent(totals.classification.f1)}。`,
    `- 按语言等权 F1 ${percent(summary.macroLanguageF1)}，按角色等权 F1 ${percent(totals.classification.macroF1)}，字符命中率 ${percent(totals.characterAccuracy)}。`,
    `- 基础角色 F1 ${percent(totals.basic.f1)}，复杂角色 F1 ${percent(totals.complex.f1)}，普通文本误染率 ${percent(totals.negativeErrorRate)}。`,
    `- 漏染 ${totals.missing}，错分 ${totals.wrongRole}，部分命中/混合 ${totals.partial}，多染负例 ${totals.extra}。范围问题 ${summary.structuralErrorCount}，一致性问题 ${summary.stabilityErrorCount ?? '未测量'}。`, ''];
  if (summary.stability) {
    lines.push('| 一致性场景 | 窗口数 | 不一致 | 一致率 |', '|---|---:|---:|---:|');
    for (const [scenario, check] of Object.entries(summary.stability)) lines.push(`| ${scenario} | ${check.windows} | ${check.mismatches} | ${percent(check.consistency)} |`);
    lines.push('');
  }
  const stress = summary.languages.filter(item => item.stress);
  if (stress.length) {
    const belowColored = stress.filter(item => item.stress.lines[0].colored > 0).length;
    const aboveColored = stress.filter(item => item.stress.lines[1].colored > 0).length;
    lines.push(`### 长行边界（${stress.length} 种语言）`, '', `4096 字节行有高亮 ${belowColored} 种语言，4097 字节行有高亮 ${aboveColored} 种语言。此结果独立于角色评分；每种语言的原始范围与着色字符数可在 JSON 查询。`, '');
  }
  lines.push('### 分语言结果', '', '| 语言 | 已评测/计划标注案例 | 标注数 | 完全命中率 | 精确率 | 召回率 | F1 | 基础 F1 | 复杂 F1 |');
  lines.push('|---|---:|---:|---:|---:|---:|---:|---:|---:|');
  for (const item of summary.languages) {
    const score = item.score;
    lines.push(`| ${item.language} | ${item.goldCases}/${item.expectedGoldCases} | ${score.units} | ${percent(score.exactAccuracy)} | ${percent(score.classification.precision)} | ${percent(score.classification.recall)} | ${percent(score.classification.f1)} | ${percent(score.basic.f1)} | ${percent(score.complex.f1)} |`);
  }
  lines.push('', '### 分角色结果', '', '| 角色 | 正确 | 误染 | 漏染 | 精确率 | 召回率 | F1 |', '|---|---:|---:|---:|---:|---:|---:|');
  for (const role of ROLES) {
    const item = totals.classification.roles[role];
    lines.push(`| ${role} | ${item.tp} | ${item.fp} | ${item.fn} | ${percent(item.precision)} | ${percent(item.recall)} | ${percent(item.f1)} |`);
  }
  lines.push('', '### 样本场景结果', '', '| 场景 | 标注数 | 完全命中率 | F1 |', '|---|---:|---:|---:|');
  for (const [kind, score] of Object.entries(summary.byKind)) lines.push(`| ${kind} | ${score.units} | ${percent(score.exactAccuracy)} | ${percent(score.classification.f1)} |`);
  lines.push('');
  if (summary.stability) {
    lines.push('### 1 MiB 视口与真实显示样本', '', '时间单位 ms，P95 取样本第 95 百分位。真实显示样本的着色比仅作诊断。10 KiB、100 KiB 全量数据及原始计时在 JSON 中。', '',
      '| 语言 | 样本行数 | 样本着色率 | 首屏冷 P95 | 首屏热 P95 | 远跳冷 P95 |', '|---|---:|---:|---:|---:|---:|');
    for (const item of summary.languages) {
      const perf = item.performance.at(-1);
      lines.push(`| ${item.language} | ${item.rich.lines} | ${percent(item.rich.coloredRatio)} | ${milliseconds(perf.cold.p95)} | ${milliseconds(perf.warm.p95)} | ${milliseconds(perf.far.p95)} |`);
    }
    lines.push('');
  }
  return lines;
}

function reportMarkdown(summary, comparison) {
  const meta = summary.metadata;
  const lines = ['# Loog 语法高亮量化基准', '',
    `- 代码基线 ${meta.commit}，评估语料 ${meta.corpusSha256}。`,
    `- 测量时间 ${meta.measuredAt}，${meta.platform} ${meta.arch}，${meta.cpu}，${meta.profile}，${meta.rustc}。`,
    `- 共 ${meta.languages} 种语言、${meta.goldCases} 个独立标注案例、${meta.richCases} 个展示样本、${meta.stressCases} 个长行边界案例。`, '',
    '预期角色按语言语法和统一角色定义编写，未经外部人工复审。按 UTF-8 字节定位，按 Unicode 字符检验每个明确标注区域。行结束符和未标注的片段不参与准确率。显式普通文本负例进入误染率，所有内置样本同时检查范围与视口一致性。', '',
    'F1 以角色标注为统计单位。完全正确的区域为 TP，错误预期角色为 FN，错误的实际角色为 FP。混合区域可产生多个不同角色的 FP。字符级指标另外报告。基础与复杂角色的分组可见评分源码。', '',
    '性能是实际内置视口高亮调用时间，包含窗口输入和结果构建。每种语言使用重复展示样本生成三个体积的文件，冷缓存为新建 Viewports，热缓存为已请求相同视口。远跳冷缓存直接请求文件末尾；后台 checkpoint 未预热。全量窗口恢复与语法角色准确率是独立检查。', '',
    '当前基准记录了同步高亮耗时；原生输入到画面呈现、FPS 和内存峰值需要在原生窗口基准中单独测量。4096/4097 字节行作为降级边界案例，常规代表样本的 F1 不覆盖超预算文件。', ''];
  for (const [engine, mode] of Object.entries(summary.modes)) lines.push(...modeMarkdown(engine === 'fallback' ? '内置高亮' : 'Tree-sitter 插件', mode));
  lines.push('## 建议目标与当前达标情况', '', '目标用于观察基线与后续调整，当前基准允许记录未达标项。', '',
    '| 指标 | 目标 | 当前 | 达标 |', '|---|---:|---:|---|');
  for (const item of summary.targets) lines.push(`| ${item.metric} | ${item.target} | ${item.current} | ${item.pass ? '是' : '否'} |`);
  lines.push('');
  lines.push('## 主题可读性', '', '| 主题 | 背景 | 低于 4.5:1 的角色数 | 角色 |', '|---|---|---:|---|');
  for (const [name, theme] of Object.entries(summary.themes)) lines.push(`| ${name} | ${theme.background} | ${theme.below4_5.length} | ${theme.below4_5.join(', ') || '无'} |`);
  lines.push('', '每种主题的全部 25 个角色及普通文本颜色、对比度见 `baseline.json`。');
  if (summary.renders) lines.push(`实际软件渲染 PNG 共 ${summary.renders.length} 张，包含默认深色和 Aura Light 的全部展示样本及角色图例。`);
  if (summary.visualReview) lines.push(`视觉审计包含 ${summary.visualReview.cases} 个相同源码的渲染场景、${summary.visualReview.imageCount} 张离屏原图，可在 [交互视觉审计](visual-review/index.html) 按角色同时圈选两个引擎的对应代码位置。`);
  if (comparison) {
    lines.push('', '## 与既有基准比较', '', '| 当前引擎 | 基准引擎 | 语言 | 基准 F1 | 当前 F1 | 变化（百分点） |', '|---|---|---|---:|---:|---:|');
    for (const item of comparison) lines.push(`| ${item.engine} | ${item.referenceEngine} | ${item.language} | ${percent(item.before)} | ${percent(item.after)} | ${item.delta === null ? '—' : (item.delta * 100).toFixed(2)} |`);
  }
  lines.push('', '## 可追溯数据', '', '- `request.json`：源码和独立人工标注。', '- `measurements.json`：实际角色字节范围、窗口检查和所有计时样本。',
    '- `baseline.json`：按语言、角色、场景聚合的结果。', '- `details.json`：全部错分、漏染、多染、范围和一致性问题，以及每个案例的得分。');
  return `${lines.join('\n')}\n`;
}

function targets(mode) {
  const {totals, languages} = mode;
  const meets = (metric, target, current, pass) => ({metric, target, current, pass});
  const count = predicate => languages.filter(predicate).length;
  const total = languages.length;
  const basicP = totals.basic.precision;
  const basicR = totals.basic.recall;
  const complex = totals.complex.macroF1;
  const languageF1 = count(item => item.score.classification.f1 >= 0.9);
  const cold = count(item => item.performance.at(-1).cold.p95 <= 100);
  const warm = count(item => item.performance.at(-1).warm.p95 <= 2);
  return [
    meets('基础角色精确率', '≥99%', percent(basicP), basicP >= 0.99),
    meets('基础角色召回率', '≥99%', percent(basicR), basicR >= 0.99),
    meets('复杂角色宏 F1', '≥95%', percent(complex), complex >= 0.95),
    meets('语言 F1 ≥90% 数量', `${total}/${total}`, `${languageF1}/${total}`, languageF1 === total),
    meets('范围错误', '0', mode.structuralErrorCount, mode.structuralErrorCount === 0),
    meets('视口一致性错误', '0', mode.stabilityErrorCount, mode.stabilityErrorCount === 0),
    meets('1 MiB 冷首屏 P95 ≤100 ms', `${total}/${total}`, `${cold}/${total}`, cold === total),
    meets('1 MiB 热视口 P95 ≤2 ms', `${total}/${total}`, `${warm}/${total}`, warm === total),
  ];
}

function compareWith(summary, previous) {
  if (summary.metadata.corpusSha256 !== previous.metadata.corpusSha256) throw new Error('cannot compare different gold corpora');
  return Object.entries(summary.modes).flatMap(([engine, mode]) => {
    const referenceEngine = previous.modes[engine] ? engine : 'fallback';
    const old = new Map(previous.modes[referenceEngine].languages.filter(item => item.complete).map(item => [item.language, item.score.classification.f1]));
    return mode.languages.map(item => {
      const before = old.get(item.language) ?? null;
      const after = item.complete ? item.score.classification.f1 : null;
      return {engine, referenceEngine, language: item.language, before, after, delta: before === null || after === null ? null : after - before};
    });
  });
}

function main() {
  const config = options(process.argv.slice(2));
  if (config.help) {
    console.log('node scripts/syntax-eval/evaluate.mjs [--out DIRECTORY] [--offline] [--release] [--render] [--visual] [--packs DIRECTORY] [--grammars MAP.json] [--raw measurements.json] [--compare baseline.json]');
    return;
  }
  mkdirSync(config.out, {recursive: true});
  const previous = config.compare ? readJson(config.compare) : undefined;
  const cases = loadCorpus(config.grammars ? readJson(config.grammars) : {});
  const request = {cases};
  const requestSha256 = hash(request);
  const corpusSha256 = hash(cases.map(({grammar, ...item}) => item));
  const packs = config.packs ? packFingerprint(config.packs) : undefined;
  const requestPath = path.join(config.out, 'request.json');
  const outputPath = path.join(config.out, 'measurements.json');
  writeJson(requestPath, request);
  let raw;
  if (config.raw) {
    raw = readJson(config.raw);
    if (raw.requestSha256 !== requestSha256 || !raw.metadata) throw new Error('measurements do not match the requested case sources and labels');
    if (packs && raw.metadata.packs?.sha256 !== packs.sha256) throw new Error('measurements do not match the specified language packages');
  } else {
    const measuredAt = new Date().toISOString();
    nativeTest('app::syntax_evaluation::export', config, {LOOG_SYNTAX_EVAL_INPUT: requestPath, LOOG_SYNTAX_EVAL_OUTPUT: outputPath,
      LOOG_SYNTAX_EVAL_PACKS: config.packs});
    raw = readJson(outputPath);
    raw.requestSha256 = requestSha256;
    raw.metadata = {measuredAt, commit: command('git', ['rev-parse', 'HEAD'], process.env, true),
      rustc: command('rustc', ['-V'], process.env, true), profile: config.release ? 'release' : 'dev (loog opt-level 2)',
      platform: os.platform(), arch: os.arch(), cpu: os.cpus()[0]?.model, logicalCpus: os.cpus().length,
      ...(packs ? {packs} : {})};
  }
  writeJson(outputPath, raw);
  if (raw.schema_version !== 1) throw new Error('unsupported native report version');
  const records = new Map(raw.cases.map(item => [`${item.language}/${item.id}`, item]));
  if (records.size !== cases.length || raw.cases.length !== cases.length || cases.some(item => !records.has(`${item.language}/${item.id}`))) throw new Error('native result is incomplete or has duplicated cases');
  const evaluation = {fallback: evaluateMode(cases, records, 'fallback')};
  if (raw.cases.some(item => item.plugin)) evaluation.plugin = evaluateMode(cases, records, 'plugin');
  const summary = {schemaVersion: 1, metadata: {...raw.metadata, corpusSha256,
      languages: new Set(cases.map(item => item.language)).size,
      goldCases: cases.filter(item => item.annotations.length).length, richCases: cases.filter(item => item.kind === 'rich').length,
      stressCases: cases.filter(item => item.kind === 'stress').length,
      viewportLines: raw.viewport_lines, coldRuns: raw.cold_runs, warmRuns: raw.warm_runs},
    themes: Object.fromEntries(Object.entries(raw.themes).map(([name, theme]) => [name, measureTheme(theme)])),
    modes: Object.fromEntries(Object.entries(evaluation).map(([name, result]) => [name, result.mode]))};
  summary.targets = targets(summary.modes.fallback);
  const comparison = previous ? compareWith(summary, previous) : undefined;
  if (comparison) summary.comparison = comparison;
  writeJson(path.join(config.out, 'baseline.json'), summary);
  writeJson(path.join(config.out, 'details.json'), Object.fromEntries(Object.entries(evaluation).map(([name, {mode, ...rest}]) => [name, rest])));
  writeFileSync(path.join(config.out, 'report.md'), reportMarkdown(summary, comparison));
  if (config.render) {
    summary.renders = renders(config);
    writeJson(path.join(config.out, 'baseline.json'), summary);
    writeFileSync(path.join(config.out, 'report.md'), reportMarkdown(summary, comparison));
  }
  if (config.visual) {
    summary.visualReview = createVisualReview({runDir: config.out, out: path.join(config.out, 'visual-review'), offline: config.offline, release: config.release});
    writeJson(path.join(config.out, 'baseline.json'), summary);
    writeFileSync(path.join(config.out, 'report.md'), reportMarkdown(summary, comparison));
  }
  console.log(`Measured ${summary.metadata.languages} languages: ${path.join(config.out, 'report.md')}`);
  if (!existsSync(path.join(config.out, 'baseline.json'))) throw new Error('missing evaluation summary');
}

if (process.argv[1] && pathToFileURL(path.resolve(process.argv[1])).href === import.meta.url) main();
