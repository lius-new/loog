// Build a resumable audit index from the recorded native measurement reports.
import fs from 'node:fs';
import path from 'node:path';
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {fileURLToPath} from 'node:url';
import {parseArgs} from 'node:util';

const here = path.dirname(fileURLToPath(import.meta.url));
const {values: flags} = parseArgs({options: {
  'work-root': {type: 'string'}, output: {type: 'string'}, loog: {type: 'string'}, plugins: {type: 'string'}, completed: {type: 'string'},
}});
if (!flags['work-root'] || !flags.output) throw new Error('Usage: node plugin-workflow-summary.mjs --work-root WORK --output REPORTS [--completed shell,c,cmake]');
const loog = path.resolve(flags.loog ?? path.join(here, '../..'));
const plugins = path.resolve(flags.plugins ?? path.join(loog, '../loog-languages'));
const output = path.resolve(flags.output);
const planResult = spawnSync(process.execPath, [path.join(loog, 'scripts/syntax-eval/plugin-workflow.mjs'), 'plan', '--work-root', path.resolve(flags['work-root']),
  '--plugins', plugins, '--completed', flags.completed ?? '', '--batch-size', '3', '--json'], {encoding: 'utf8', windowsHide: true, cwd: loog});
if (planResult.error || planResult.status !== 0) throw new Error(planResult.error ?? planResult.stderr);
const plan = JSON.parse(planResult.stdout);
const read = file => JSON.parse(fs.readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
const percent = value => `${(value * 100).toFixed(2)}%`;
const lineCount = source => source.split('\n').length - Number(source.endsWith('\n'));
const sum = (items, key) => items.reduce((total, item) => total + item[key], 0);
function annotationCoverage(cases) {
  let visible = 0;
  let annotatedVisible = 0;
  for (const item of cases.filter(item => ['representative', 'rich'].includes(item.kind))) {
    let offset = 0;
    let index = 0;
    for (const character of item.source) {
      const end = offset + Buffer.byteLength(character);
      while (item.annotations[index]?.end <= offset) index++;
      const annotation = item.annotations[index];
      if (/\S/u.test(character)) {
        visible++;
        if (annotation && annotation.start <= offset && annotation.end >= end) annotatedVisible++;
      }
      offset = end;
    }
  }
  return {visible, annotatedVisible};
}

function repeatedTiming(file, cases) {
  if (!fs.existsSync(file)) return null;
  const timing = read(file);
  const expected = new Set(cases.map(item => item.id));
  return Object.fromEntries(['before', 'after'].map(panel => {
    if (!Array.isArray(timing[panel]) || timing[panel].length !== expected.size) throw new Error(`Incomplete repeated ${panel} timing`);
    const seen = new Set();
    const rows = timing[panel].map(item => {
      // The first sequential plugin reviews recorded case/ms; the parallel
      // workflow uses id/samples for the same three native observations.
      const id = item.id ?? item.case;
      const samples = item.samples ?? item.ms;
      if (!expected.has(id) || seen.has(id) || !Array.isArray(samples) || samples.length !== 3 ||
          samples.some(value => !Number.isFinite(value) || value < 0)) throw new Error(`Invalid repeated ${panel} timing for ${id}`);
      seen.add(id);
      const median = [...samples].sort((a, b) => a - b)[1];
      if (!Number.isFinite(item.median) || Math.abs(item.median - median) > 1e-6) throw new Error(`Timing median mismatch for ${id}`);
      return {id, samples, median};
    });
    return [panel, rows];
  }));
}
fs.mkdirSync(output, {recursive: true});

const audited = [];
const incomplete = [];
const roleCounts = new Map();
for (const plugin of plan.plugins) {
  if (plugin.status !== 'completed') continue;
  const directory = path.join(output, plugin.language);
  try {
    const data = path.join(directory, 'data');
    const request = read(path.join(data, 'request.json'));
    const before = read(path.join(data, 'before-summary.json'));
    const after = read(path.join(data, 'after-summary.json'));
    const timingFile = path.join(data, 'timing.json');
    const timing = repeatedTiming(timingFile, request.cases);
    if (before.requestSha256 !== after.requestSha256 || !fs.existsSync(path.join(directory, 'index.html')) ||
      !fs.existsSync(path.join(directory, 'report.md'))) throw new Error('Incomplete or incomparable review');
    const original = before.modes.plugin.all;
    const candidate = after.modes.plugin.all;
    const rich = request.cases.find(item => item.kind === 'rich');
    const fixed = after.comparison.fixed.length;
    const regressed = after.comparison.regressed.length;
    const structural = after.modes.plugin.structuralErrors.length;
    if (original.units !== candidate.units || original.exact + fixed - regressed !== candidate.exact) throw new Error('Inconsistent score totals');
    const packageFiles = fs.readdirSync(directory).filter(name => name.endsWith('-local-candidate.loogext'));
    if (packageFiles.length !== 1) throw new Error('Missing or duplicated candidate archive');
    const candidateArchive = packageFiles[0];
    const candidateSha256 = createHash('sha256').update(fs.readFileSync(path.join(directory, candidateArchive))).digest('hex');
    const acceptanceFile = path.join(data, 'acceptance.json');
    const acceptance = fs.existsSync(acceptanceFile) ? read(acceptanceFile) : null;
    const expectedSha256 = acceptance ? acceptance.candidateSha256 :
      fs.readFileSync(path.join(directory, 'report.md'), 'utf8').match(/候选安装包 SHA-256 `([a-f0-9]{64})`/)?.[1];
    if (candidateSha256 !== expectedSha256) throw new Error('Candidate archive checksum mismatch');
    if (!timing && acceptance?.timingComplete !== false) throw new Error('Missing repeated timing without an explicit queue record');
    audited.push({language: plugin.language, id: plugin.id, trial: acceptance?.trial ?? null, units: candidate.units, fallback: before.modes.fallback.all.exact,
      before: original.exact, after: candidate.exact, fixed, regressed, structural, beforeF1: original.classification.f1,
      afterF1: candidate.classification.f1, negative: candidate.negative, negativeWrong: candidate.negativeWrong,
      representativeLines: sum(request.cases.filter(item => item.kind === 'representative').map(item => ({lines: lineCount(item.source)})), 'lines'),
      richLines: rich ? lineCount(rich.source) : 0, beforeMedianMs: timing?.before.find(item => item.id === rich?.id)?.median ?? null,
      afterMedianMs: timing?.after.find(item => item.id === rich?.id)?.median ?? null, timingComplete: timing !== null,
      ...annotationCoverage(request.cases),
      candidateArchive, candidateSha256,
      images: fs.readdirSync(path.join(directory, 'images')).filter(name => name.endsWith('.png')).length});
    for (const [mode, scores] of [['fallback', before.modes.fallback.all], ['before', original], ['after', candidate]]) {
      for (const [role, values] of Object.entries(scores.classification.roles)) {
        if (!roleCounts.has(role)) roleCounts.set(role, Object.fromEntries(['fallback', 'before', 'after'].map(engine => [engine, {tp: 0, fp: 0, fn: 0}])));
        const count = roleCounts.get(role)[mode];
        for (const key of ['tp', 'fp', 'fn']) count[key] += values[key];
      }
    }
  } catch (error) { incomplete.push({language: plugin.language, reason: error.message}); }
}
const totals = Object.fromEntries(['units', 'fallback', 'before', 'after', 'fixed', 'regressed', 'structural', 'negative', 'negativeWrong', 'representativeLines', 'richLines', 'visible', 'annotatedVisible', 'images'].map(key => [key, sum(audited, key)]));
const ratio = (numerator, denominator) => denominator ? numerator / denominator : null;
const roleTotals = Object.fromEntries([...roleCounts].map(([role, engines]) => [role, Object.fromEntries(Object.entries(engines).map(([engine, counts]) => [engine, {
  ...counts, precision: ratio(counts.tp, counts.tp + counts.fp), recall: ratio(counts.tp, counts.tp + counts.fn),
  f1: ratio(2 * counts.tp, 2 * counts.tp + counts.fp + counts.fn),
}]))]));
const timingPending = audited.filter(item => !item.timingComplete).map(item => item.language);
const timingPendingSelections = audited.filter(item => !item.timingComplete).map(item => `${item.language}:${item.trial}`);
const progress = {pluginTotal: plan.total, applied: plan.total - plan.remaining, audited: audited.length, remaining: plan.remaining,
  timingCompleted: audited.length - timingPending.length, timingPending, timingPendingSelections, noPlugin: plan.noPlugin, totals, roleTotals, completed: audited, incomplete, batches: plan.batches};
const rows = audited.map(item => `| ${item.language} | ${item.representativeLines} + ${item.richLines} | ${item.units} | ${percent(item.annotatedVisible / item.visible)} | ${percent(item.fallback / item.units)} | ${percent(item.before / item.units)} | ${percent(item.after / item.units)} | ${percent(item.afterF1)} | ${item.fixed} | ${item.regressed} | [视觉](${item.language}/index.html) · [报告](${item.language}/report.md) |`);
const metric = value => value === null ? '—' : percent(value);
const roles = Object.entries(roleTotals).map(([role, scores]) => `| ${role} | ${scores.after.tp + scores.after.fn} | ${metric(scores.fallback.f1)} | ${metric(scores.before.f1)} | ${metric(scores.after.f1)} | ${scores.after.fn} |`);
const elapsed = audited.map(item => `| ${item.language} | ${item.beforeMedianMs?.toFixed(2) ?? '—'} | ${item.afterMedianMs?.toFixed(2) ?? '—'} | ${item.beforeMedianMs && item.afterMedianMs ? `${(item.afterMedianMs / item.beforeMedianMs).toFixed(2)}×` : '—'} |`);
const embeddedFile = path.join(output, 'final-embedded-stack.json');
const embedded = fs.existsSync(embeddedFile) ? read(embeddedFile).hosts : [];
const lines = ['# Loog 插件高亮改善总览', '', `现有插件 ${plan.total} 个，已应用 ${progress.applied} 个，已汇总验证 ${progress.audited} 个，剩余 ${plan.remaining} 个。`, '',
  `已完成独立重复计时 ${progress.timingCompleted} 个，计时队列 ${timingPending.length} 个。`, '',
  `完整代表性代码及复杂编辑器样例合计 ${totals.representativeLines + totals.richLines} 行，全部独立金标 ${totals.units} 处。修复 ${totals.fixed} 处，新增标注错误 ${totals.regressed} 处，范围结构错误 ${totals.structural} 处；离屏图共 ${totals.images} 张。`, '',
  `原版 ${percent(totals.before / totals.units)}，最终候选 ${percent(totals.after / totals.units)}。各语言样例的标注数量不同，此处合计按标注数量加权。`, '',
  '## 各语言量化及视觉评估', '', '完整语料与复杂样例的金标覆盖率按非空白 Unicode 字符计算，补充专项评估另见相应报告。', '',
  '| 语言 | 完整语料 + 复杂样例行数 | 标注 | 金标覆盖率 | 兜底 | 原版 | 候选 | 候选 F1 | 修复 | 回归 | 审计 |', '|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|', ...rows, '',
  '## 语义角色汇总', '', '各角色 F1 使用已复核语言中的 TP、FP、FN 总数计算。普通文本负例单独计量。', '',
  '| 角色 | 期望标注 | 兜底 F1 | 原版 F1 | 候选 F1 | 候选 FN |', '|---|---:|---:|---:|---:|---:|', ...roles, '',
  `普通文本负例 ${totals.negative} 处，候选误染 ${totals.negativeWrong} 处。`, '',
  '## 原生整文件重复计时', '', '各语言复杂编辑器样例的原版与候选三次测量中位数。探针包含查询编译，编辑器缓存后增量延迟仍需独立实测。', '', '| 语言 | 原版 ms | 候选 ms | 耗时比例 |', '|---|---:|---:|---:|', ...elapsed, '',
  ...(timingPending.length ? [`待独立串行计时 ${timingPending.join('、')}。`, ''] : []),
  ...(embedded.length ? ['## 最终嵌入语言安装组合复测', '', '| 宿主 | 冻结依赖候选 | 最终安装组合 | 修复 | 新增差异 | 报告 |', '|---|---:|---:|---:|---:|---|',
    ...embedded.map(item => `| ${item.language} | ${item.frozenCandidateExact}/${item.units} | ${item.finalStackExact}/${item.units} | ${item.fixed} | ${item.regressed} | [详情](${item.language}/final-stack.md) |`), ''] : []),
  '## 待处理', '', plan.remaining ? `后续 ${plan.batches.length} 批，下一批 ${plan.batches[0].languages.join('、')}。` : '所有现有插件均已处理。', '',
  ...plan.batches.map(item => `- 第 ${item.batch} 批 · ${item.languages.join('、')}`), '', `缺少对应插件目录的内置语言 ${plan.noPlugin.join('、') || '无'}。`, '',
  ...(incomplete.length ? ['## 未能汇总的已应用插件', '', ...incomplete.map(item => `- ${item.language} · ${item.reason}`), ''] : []),
  '[完整机器可读进度及指标](progress.json) · [分批计划](batch-plan.json)', ''];
fs.writeFileSync(path.join(output, 'overview.md'), lines.join('\n'));
fs.writeFileSync(path.join(output, 'progress.json'), `${JSON.stringify(progress, null, 2)}\n`);
fs.writeFileSync(path.join(output, 'batch-plan.json'), `${JSON.stringify(plan, null, 2)}\n`);
console.log(`${progress.audited}/${progress.pluginTotal} audits verified, ${progress.remaining} remaining; ${timingPending.length} timing queued; ${totals.fixed} fixed, ${totals.regressed} regressed`);
if (incomplete.length) process.exitCode = 1;
