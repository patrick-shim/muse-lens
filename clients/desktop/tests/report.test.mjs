// The button of the report runs `muselens app report` and shows the file that it names.
import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { reporter } from '../out/test/report.mjs';

test('the file of the command is shown, and made once when it is asked for twice', { skip: process.platform === 'win32' && 'the command here is a script' }, async (t) => {
  const folder = mkdtempSync(join(tmpdir(), 'muselens-report-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const command = join(folder, 'muselens');
  const asked = join(folder, 'asked');
  const says = (code) =>
    writeFileSync(command, `#!${process.execPath}\nrequire('node:fs').appendFileSync(${JSON.stringify(asked)}, process.argv.slice(2).join(' ') + '\\n');\n${code}`, { mode: 0o700 });
  const shown = [];
  const failed = [];
  const report = reporter(command, '/data', (file) => shown.push(file), (_error, code) => failed.push(code));
  says(`console.log('{"checks":[],"file":"/data/report.txt"}');`);
  assert.deepEqual(await Promise.all([report(), report()]), [true, true]);
  assert.deepEqual(shown, ['/data/report.txt']);
  assert.equal(readFileSync(asked, 'utf8'), 'app --data /data --json report\n');
  for (const code of ['process.exit(1);', `console.log('nothing');`]) {
    says(code);
    assert.equal(await report(), false);
  }
  assert.equal(shown.length, 1);
  assert.deepEqual(failed, ['report_failed', 'report_failed']);
});
