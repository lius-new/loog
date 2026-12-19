// Run Loog from source with extensions that live in their own repositories.
//
//   node scripts/extensions/dev.mjs <extension folder…> [options] [-- <cargo run arguments>]
//
//   node scripts/extensions/dev.mjs ../loog-languages/loog.lang.bash ../loog-lsp-rust-analyzer
//
// For each folder it builds the package (unless --no-build), stages the newest
// package for this machine with `loog-ext dev`, then starts `cargo run` with
// LOOG_EXTENSIONS_DIR pointing at the staged folder. Your own extensions
// directory is not touched. After rebuilding an extension, stop the app and run
// the command again, or build it by hand, run `loog-ext dev` and use
// `workspace::ReloadExtensions` in the running app.
//
// Options:
//   --no-build          use the .loogext files already in each folder's dist/
//   --to <dir>          staging folder (default: target/dev-extensions)
//   --loog-ext <path>   loog-ext.mjs (default: $LOOG_EXT or ../loog-extensions/scripts/loog-ext.mjs)
//   --no-run            stage only; print the command that starts the app
//   --release           pass --release to cargo run
//
// A folder is built with `node scripts/build.mjs <this platform>` when it has
// scripts/build.mjs, otherwise with `node build.mjs`. `npm ci` runs first when
// node_modules is missing. LOOG_SOURCE defaults to this checkout.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', '..');

function fail(message) {
  console.error(message);
  process.exit(1);
}

function parse(argv) {
  const split = argv.indexOf('--');
  const own = split < 0 ? argv : argv.slice(0, split);
  const cargoArgs = split < 0 ? [] : argv.slice(split + 1);
  const options = { build: true, run: true, release: false };
  const folders = [];
  for (let i = 0; i < own.length; i++) {
    const arg = own[i];
    if (arg === '--no-build') options.build = false;
    else if (arg === '--no-run') options.run = false;
    else if (arg === '--release') options.release = true;
    else if (arg === '--to' || arg === '--loog-ext') {
      if (own[i + 1] === undefined) fail(`Missing value: ${arg}`);
      options[arg === '--to' ? 'to' : 'looge'] = own[++i];
    } else if (arg.startsWith('--')) fail(`Unknown option: ${arg}`);
    else folders.push(path.resolve(arg));
  }
  if (!folders.length) fail('Name at least one extension folder. See the header of scripts/extensions/dev.mjs.');
  return { options, folders, cargoArgs };
}

function run(label, command, args, { cwd = root, env = process.env } = {}) {
  console.log(`\n== ${label}`);
  const result = spawnSync(command, args, {
    cwd,
    env,
    stdio: 'inherit',
    // npm is a .cmd file on Windows.
    shell: process.platform === 'win32' && command === 'npm',
  });
  if (result.error) fail(`${label}: ${result.error.message}`);
  if (result.status !== 0) fail(`${label} failed`);
}

const { options, folders, cargoArgs } = parse(process.argv.slice(2));

const looge = path.resolve(
  options.looge ?? process.env.LOOG_EXT ?? path.join(root, '..', 'loog-extensions', 'scripts', 'loog-ext.mjs'),
);
if (!fs.existsSync(looge)) fail(`loog-ext not found at ${looge}. Pass --loog-ext <path> or set LOOG_EXT.`);

const { hostPlatform } = await import(pathToFileURL(path.join(path.dirname(looge), 'lib', 'platform.mjs')));
const platform = hostPlatform();
const staging = path.resolve(options.to ?? path.join(root, 'target', 'dev-extensions'));
const env = { ...process.env, LOOG_SOURCE: process.env.LOOG_SOURCE ?? root };

// `<id>-<version>-<platform>.loogext`; the newest file of each id and platform wins.
// Ids and platforms both contain hyphens (`loog.lsp.rust-analyzer`, `windows-x86_64`).
const NAME = /^(.+?)-\d+\.\d+\.\d+[^-]*-(.+)\.loogext$/;
function newestPackages(folder) {
  const dist = path.join(folder, 'dist');
  if (!fs.existsSync(dist)) return [];
  const best = new Map();
  for (const name of fs.readdirSync(dist)) {
    const match = NAME.exec(name);
    if (!match) continue;
    const file = path.join(dist, name);
    const time = fs.statSync(file).mtimeMs;
    const key = `${match[1]}@${match[2]}`;
    if (!best.has(key) || time > best.get(key).time) best.set(key, { file, time });
  }
  return [...best.values()].map((entry) => entry.file);
}

const packages = [];
for (const folder of folders) {
  if (!fs.existsSync(folder)) fail(`No such folder: ${folder}`);
  const name = path.basename(folder);
  if (options.build) {
    if (!fs.existsSync(path.join(folder, 'node_modules'))) {
      run(`${name}: npm ci`, 'npm', ['ci', '--ignore-scripts'], { cwd: folder, env });
    }
    const nested = path.join(folder, 'scripts', 'build.mjs');
    if (fs.existsSync(nested)) {
      run(`${name}: build for ${platform}`, process.execPath, [nested, platform], { cwd: folder, env });
    } else if (fs.existsSync(path.join(folder, 'build.mjs'))) {
      run(`${name}: build`, process.execPath, ['build.mjs'], { cwd: folder, env });
    } else {
      fail(`${name}: no build.mjs or scripts/build.mjs. Build it yourself and pass --no-build.`);
    }
  }
  const found = newestPackages(folder);
  if (!found.length) fail(`${name}: no .loogext in ${path.join(folder, 'dist')}`);
  packages.push(...found);
}

run('stage with loog-ext dev', process.execPath, [looge, 'dev', ...packages, '--to', staging], { env });

const cargo = ['run', ...(options.release ? ['--release'] : []), ...cargoArgs];
if (!options.run) {
  console.log(`\nStaged in ${staging}. Start the app with:`);
  console.log(`  $env:LOOG_EXTENSIONS_DIR = "${staging}"; cargo ${cargo.join(' ')}`);
  process.exit(0);
}
run('cargo run', 'cargo', cargo, { env: { ...env, LOOG_EXTENSIONS_DIR: staging } });
