import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

const script = fs.readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), 'installer.iss'), 'utf8');
const lines = script.split(/\r?\n/);
const rows = lines.filter(line => line.includes(String.raw`Software\Classes\loog`));

test('the installer offers the link scheme as a task that is on by default', () => {
  const task = lines.find(line => line.startsWith('Name: "registerlinks"'));
  assert.ok(task, 'registerlinks task');
  assert.ok(!/Flags:[^;]*unchecked/.test(task), 'must not be unchecked by default');
});

test('the scheme opens Loog with the link after a double dash', () => {
  const command = rows.find(line => line.includes(String.raw`shell\open\command`));
  assert.ok(command, 'open command');
  assert.ok(command.includes(String.raw`ValueData: """{app}\{#AppExeName}"" -- ""%1"""`), command);
  assert.ok(command.includes('Tasks: registerlinks'));
});

test('the scheme is declared as a URL protocol and removed when the task is off or on uninstall', () => {
  assert.ok(rows.some(line => line.includes('"URL Protocol"')));
  assert.ok(rows.some(line => line.includes('Flags: deletekey; Tasks: not registerlinks')));
  assert.ok(rows.some(line => line.includes('ValueData: "URL:Loog Link"') && line.includes('uninsdeletekey')));
});

test('every row of the scheme belongs to the task', () => {
  for (const line of rows) {
    assert.ok(/Tasks: (not )?registerlinks/.test(line), line);
  }
});
