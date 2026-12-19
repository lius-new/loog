// Builds the large Go fixture of the native editor benchmark from real Go source.
//
// The declarations of the Go standard library's non-test files are joined in path
// order until the file has enough lines; each file's `package` clause and imports are
// left out, so what remains is one long run of declarations that parses without errors
// in the host. A 1500-character string literal is placed on a line near the middle,
// because the benchmark also measures editing next to a long line.
//
//   node scripts/syntax-eval/bench-fixture.mjs [--src <go src dir>] [--out <file>] [--lines <n>]
import {createHash} from 'node:crypto';
import {spawnSync} from 'node:child_process';
import {mkdirSync, readdirSync, readFileSync, writeFileSync} from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../..');
const options = {out: path.join(root, '.tmp', 'editor-bench', 'big.go'), lines: 50000};
for (let i = 2; i < process.argv.length; i++) {
  const flag = process.argv[i];
  if (flag === '--src') options.src = path.resolve(process.argv[++i]);
  else if (flag === '--out') options.out = path.resolve(process.argv[++i]);
  else if (flag === '--lines') options.lines = Number(process.argv[++i]);
  else throw new Error(`unknown option: ${flag}`);
}
if (!Number.isSafeInteger(options.lines) || options.lines < 46000) {
  throw new Error('--lines must be at least 46000: the benchmark needs a file of 45000 lines or more');
}
if (!options.src) {
  const goroot = spawnSync('go', ['env', 'GOROOT'], {encoding: 'utf8'});
  if (goroot.status !== 0) throw new Error('go is not installed; pass --src <a directory of Go source>');
  options.src = path.join(goroot.stdout.trim(), 'src');
}

function* walk(directory) {
  const entries = readdirSync(directory, {withFileTypes: true}).sort((a, b) => (a.name < b.name ? -1 : 1));
  for (const entry of entries) {
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      if (entry.name !== 'testdata' && entry.name !== 'vendor' && !entry.name.startsWith('.')) yield* walk(full);
    } else if (entry.name.endsWith('.go') && !entry.name.endsWith('_test.go')) yield full;
  }
}

// The lines of a Go file without its package clause and imports.
function declarations(text) {
  const kept = [];
  let imports = false;
  for (const line of text.split(/\r?\n/)) {
    if (imports) {
      if (line.startsWith(')')) imports = false;
    } else if (/^package\s/.test(line)) {
      // dropped
    } else if (/^import\s*\(/.test(line)) {
      imports = !/\)\s*$/.test(line);
    } else if (!/^import\s/.test(line)) {
      kept.push(line);
    }
  }
  return kept;
}

const lines = ['package bench', ''];
let files = 0;
for (const file of walk(options.src)) {
  lines.push(...declarations(readFileSync(file, 'utf8')));
  files += 1;
  if (lines.length >= options.lines) break;
}
if (lines.length < options.lines) throw new Error(`only ${lines.length} lines found under ${options.src}`);
lines.length = options.lines;
// Cut at the end of a declaration so the file stays well formed.
while (lines[lines.length - 1] !== '}') lines.pop();

// The long line goes after the declaration that ends nearest to the middle.
const middle = lines.length >> 1;
let at = middle;
while (at < lines.length && lines[at] !== '}') at += 1;
lines.splice(at + 1, 0, `var LongText = "${'x'.repeat(1500)}"`);

const source = `${lines.join('\n')}\n`;
mkdirSync(path.dirname(options.out), {recursive: true});
writeFileSync(options.out, source);
console.log(JSON.stringify({
  out: options.out, files, lines: lines.length, bytes: Buffer.byteLength(source),
  longLine: at + 2, sha256: createHash('sha256').update(source).digest('hex'),
}, null, 2));
