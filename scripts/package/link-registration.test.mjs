import test from 'node:test';
import assert from 'node:assert/strict';
import {desktopEntry, INSTALL_SCRIPT} from './linux/index.mjs';
import {infoPlist} from './macos/index.mjs';

test('the Linux menu entry handles the link scheme and takes links as arguments', () => {
  const entry = desktopEntry('/opt/loog/Loog');
  const exec = entry.split('\n').find(line => line.startsWith('Exec='));
  assert.equal(exec, 'Exec=/opt/loog/Loog %U');
  const mime = entry.split('\n').find(line => line.startsWith('MimeType=')).slice('MimeType='.length);
  assert.ok(mime.split(';').includes('x-scheme-handler/loog'), mime);
  assert.ok(mime.split(';').includes('text/plain'), mime);
});

test('the Linux install script makes Loog the handler and keeps %U when it rewrites Exec', () => {
  assert.match(INSTALL_SCRIPT, /xdg-mime default loog\.desktop x-scheme-handler\/loog/);
  assert.match(INSTALL_SCRIPT, /Exec=\$app_dir\/Loog %U\|/);
  assert.doesNotMatch(INSTALL_SCRIPT, /%F/);
});

test('the macOS bundle declares the link scheme', () => {
  const plist = infoPlist('1.2.3');
  assert.match(plist, /<key>CFBundleURLTypes<\/key>\s*<array>\s*<dict>/);
  assert.match(plist, /<key>CFBundleURLSchemes<\/key>\s*<array>\s*<string>loog<\/string>\s*<\/array>/);
  assert.match(plist, /<key>CFBundleURLName<\/key>\s*<string>[^<]+<\/string>/);
  assert.match(plist, /<key>CFBundleVersion<\/key>\s*<string>1\.2\.3<\/string>/);
});
