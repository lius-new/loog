// The native editor benchmark currently requires a large in-memory Go file.
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {mkdirSync, readFileSync, writeFileSync} from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import {fileURLToPath} from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const options = {out: path.join(root, '.tmp', 'syntax-eval-native'), rounds: 3};
for (let i = 2; i < process.argv.length; i++) {
  const flag = process.argv[i];
  if (flag === '--out') options.out = path.resolve(process.argv[++i]);
  else if (flag === '--rounds') options.rounds = Number(process.argv[++i]);
  else if (flag === '--offline') options.offline = true;
  else if (flag === '--skip-build') options.skipBuild = true;
  else throw new Error(`unknown option: ${flag}`);
}
if (!Number.isSafeInteger(options.rounds) || options.rounds <= 0) throw new Error('rounds must be positive');

function run(program, args, env = process.env, capture = false) {
  const result = spawnSync(program, args, {cwd: root, env, encoding: 'utf8', stdio: capture ? 'pipe' : 'inherit'});
  if (result.error) throw result.error;
  if (result.status !== 0) throw new Error(`${program} failed (${result.status}): ${result.stderr ?? ''}`);
  return result.stdout?.trim();
}

if (!options.skipBuild) run('cargo', ['build', '--locked', ...(options.offline ? ['--offline'] : []), '-p', 'loog', '--bin', 'Loog', '--features', 'editor-bench']);
mkdirSync(options.out, {recursive: true});
const fixture = path.join(options.out, 'native-bench.go');
const lines = ['package bench', ''];
for (let i = 0; i < 46000; i++) {
  lines.push(i === 23000 ? `var LongText = "${'x'.repeat(1500)}"` : `func sample${i}(value int) int { return value + ${i} }`);
}
const source = `${lines.join('\n')}\n`;
writeFileSync(fixture, source);
const output = path.join(options.out, 'native-editor-go.json');
const executable = path.join(root, 'target', 'debug', process.platform === 'win32' ? 'Loog.exe' : 'Loog');
const metadata = {
  measuredAt: new Date().toISOString(), commit: run('git', ['rev-parse', 'HEAD'], process.env, true),
  rustc: run('rustc', ['-V'], process.env, true), cpu: os.cpus()[0]?.model, platform: os.platform(),
  arch: os.arch(), profile: 'dev (loog opt-level 2, editor-bench)', fixture: path.basename(fixture),
  bytes: Buffer.byteLength(source), lines: lines.length, sha256: createHash('sha256').update(source).digest('hex'),
};
writeFileSync(path.join(options.out, 'native-editor-go-metadata.json'), JSON.stringify(metadata, null, 2) + '\n');
run(executable, [], {...process.env, LOOG_EDITOR_BENCH_FILE: fixture, LOOG_EDITOR_BENCH_OUT: output, LOOG_EDITOR_BENCH_ROUNDS: String(options.rounds)});
const report = JSON.parse(readFileSync(output, 'utf8'));
if (report.error || !Object.keys(report.scenarios).length || report.rounds !== options.rounds) throw new Error('native editor benchmark did not complete');

const rows = ['# Loog 原生 Go 大文件编辑器基准', '', `- 代码基线 ${metadata.commit}，${metadata.lines} 行，${metadata.bytes} 字节，${report.rounds} 轮，目标 ${report.target_hz} Hz。`,
  `- ${metadata.cpu}，${metadata.profile}。`, '', '原生输入到变化帧与高亮角色正确性独立测量。该性能数据代表已有原生 benchmark 支持的无插件 Go 工作负载。', '',
  '| 场景 | 呈现帧数 | 有效 FPS | 输入到画面 P95/ms | P99/ms | 帧间隔 P95/ms | >33ms 帧间隔比例 |', '|---|---:|---:|---:|---:|---:|---:|---:|'];
const fixed = value => typeof value === 'number' ? value.toFixed(2) : '—';
for (const [name, scenario] of Object.entries(report.scenarios)) {
  const intervals = scenario.frame_interval_ms?.samples;
  const ratio = intervals ? `${(100 * scenario.intervals_over_33_ms / intervals).toFixed(2)}%` : '—';
  rows.push(`| ${name} | ${scenario.presented_frames} | ${fixed(scenario.effective_fps)} | ${fixed(scenario.input_to_present_ms?.p95)} | ${fixed(scenario.input_to_present_ms?.p99)} | ${fixed(scenario.frame_interval_ms?.p95)} | ${ratio} |`);
}
rows.push('', '逐帧时间及 UI 队列、布局、绘制各阶段的统计保存在 `native-editor-go.json`。');
writeFileSync(path.join(options.out, 'native-editor-go.md'), `${rows.join('\n')}\n`);
console.log(`Native benchmark: ${output}`);
