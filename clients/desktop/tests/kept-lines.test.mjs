// The lines that the app and the caption program keep on this computer, on their way to the server.
import assert from 'node:assert/strict';
import { appendFileSync, mkdtempSync, readFileSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { format } from 'node:util';
import { ofScripts } from './host/system.mjs';

const { keptLine, NUMBERS, SWITCHES, WORDS } = await ofScripts('src/main/logs/kept-line.ts');
const { Follow } = await ofScripts('src/main/logs/follow.ts');
const { Log } = await ofScripts('src/main/logs/log.ts');

const at = '2026-12-28T10:00:00.123Z';
const told = (level, fields) => keptLine({ timestamp: at, level, fields }, 'muselens-app', '0.00.26');
function folder(t) {
  const place = mkdtempSync(join(tmpdir(), 'kept-'));
  t.after(() => rmSync(place, { recursive: true, force: true }));
  return place;
}

test('a request keeps its numbers under the common names', () => {
  const { id, ...line } = told('WARN', { code: 'request', source: 'cli', request: 'profile-add', profile: 'demo.haru_1', result: 503, elapsed_ms: 12.4, until: undefined });
  assert.ok(id);
  assert.deepEqual(line, {
    timestamp: at, level: 'warn', service: 'muselens-app', version: '0.00.26', event: 'request', duration_ms: 12, status_code: 503,
    fields: { source: 'cli', request: 'profile-add', profile: 'demo.haru_1' },
  });
  assert.equal(told('INFO', { code: 'request', result: 'done' }).fields.result, 'done');
});

test('the number of the job stands where the server looks for it', () => {
  const job = '0a4b9e7c-8b2f-4e6e-9a45-6f9b7f442f10';
  const line = told('WARN', { code: 'run_ended', trace_id: job, phase: 'failed' });
  assert.equal(line.trace_id, job);
  assert.deepEqual(line.fields, { phase: 'failed' });
  assert.equal('trace_id' in told('WARN', { code: 'run_ended', trace_id: 'demo.haru_1' }), false);
});

test('the field that could not be read is told, and never as a sentence', () => {
  const misfit = 'JobWorklistResponse.posts.0.discovery_position:maximum';
  const line = told('WARN', { code: 'run_ended', phase: 'needs_attention', situation: 'server_unread', misfit });
  assert.deepEqual(line.fields, { phase: 'needs_attention', situation: 'server_unread', misfit });
  assert.deepEqual(told('WARN', { code: 'run_ended', misfit: 'what stood there' }).fields, {});
  // The caption program has no run, and its sentence stays here.
  const caption = 'CaptionFinished.ended:required';
  const { event, fields } = told('WARN', { code: 'answer_unread', misfit: caption, message: `An answer of the server could not be read: ${caption}` });
  assert.deepEqual([event, fields], ['answer_unread', { misfit: caption }]);
});

test('no sentence, no path and no name of the owner leaves the computer', () => {
  const secret = '홍길동';
  const lines = [
    told('INFO', { code: 'folder_moved', from: `/Users/${secret}/a`, to: 'C:\\Users\\gildong\\b' }),
    told('WARN', { code: 'folder', state: 'moved', folder: '/Users/gildong/Library', why: 'EACCES /Users/gildong' }),
    told('INFO', { code: 'notified', title: `${secret} 수집을 마쳤습니다`, cause: 'run:needs_you' }),
    told('INFO', { code: 'request', request: 'caption-name', name: 'gildong-mac', profile: '/Users/gildong' }),
    told('WARN', { code: 'person_check_failed', photo: 7, error: 'https://example.com/gildong' }),
    told('WARN', { code: 'run_ended', phase: 'failed', message: `${secret}의 사진` }),
  ];
  assert.doesNotMatch(JSON.stringify(lines), /gildong|홍길동|Users|example/);
  assert.equal(lines[2].fields.cause, 'run:needs_you');
  assert.equal(lines[4].fields.photo, 7);
  assert.equal(told('INFO', { code: 'activity', message: '사진을 받았습니다.' }), undefined);
  assert.equal(told('INFO', { code: 'Two words' }), undefined);
});

test('the server knows every name', () => {
  const known = readFileSync(new URL('../../../server/crates/logs/src/fields.rs', import.meta.url), 'utf8');
  // Of a profile the server writes the number.
  const missing = [...NUMBERS, ...SWITCHES, ...WORDS].filter((name) => name !== 'profile' && !known.includes(`"${name}"`));
  assert.deepEqual(missing, []);
});

test('an error tells its kind and its places, not what it said', () => {
  const error = Object.assign(new TypeError('no /Users/gildong/photo.jpg'), { code: 'ENOSPC' });
  error.stack = 'TypeError: no /Users/gildong/photo.jpg\n    at save (/Users/gildong/My App/out/main.js:12:34)\n    at C:\\Users\\gildong\\main.js:5:6\n    at node:internal/fs:7:8';
  const line = told('ERROR', { code: 'error', build: 3, message: format(error) });
  assert.equal(line.error_type, 'enospc');
  assert.equal(line.stack_trace, 'main.js:12:34\nmain.js:5:6\nfs:7:8');
  assert.doesNotMatch(JSON.stringify(line), /gildong|photo/);
  assert.equal(told('ERROR', { code: 'error', message: 'TypeError: x' }).error_type, 'type_error');
  assert.equal(told('ERROR', { code: 'error', message: 'only words' }).error_type, undefined);
});

test('a place on Windows is a file and a line, whatever the folder of the owner is called', () => {
  const home = 'C:\\Users\\홍길동 Gildong (PC)';
  for (const [at, place] of [
    [`at save (${home}\\AppData\\Local\\MuseLens\\app.asar\\out\\main.js:12:34)`, 'main.js:12:34'],
    [`at async ${home}\\out\\main.js:5:6`, 'main.js:5:6'],
    [`at file:///C:/Users/gildong/out/main.js:7:8`, 'main.js:7:8'],
    [`at \\\\gildong-nas\\home\\main.js:9:1`, 'main.js:9:1'],
  ]) {
    const line = told('ERROR', { code: 'error', message: `Error: EPERM: open '${home}\\photo.jpg'\n    ${at} {\n  code: 'EPERM',\n  path: '${home}\\photo.jpg'\n}` });
    assert.equal(line.stack_trace, place);
    assert.equal(line.error_type, 'eperm');
    assert.doesNotMatch(JSON.stringify(line), /gildong|홍길동|Users|photo|PC/i);
  }
});

test('a line that the disk refuses is still told', (t) => {
  const place = folder(t);
  writeFileSync(join(place, 'file'), '');
  const log = new Log(join(place, 'file', 'logs'));
  const heard = [];
  log.also = ({ fields }) => heard.push(fields.code);
  const { write } = process.stderr;
  process.stderr.write = () => true;
  t.after(() => (process.stderr.write = write));
  log.write('INFO', { code: 'app_started' });
  assert.deepEqual(heard, ['app_started']);
});

test('only what comes from now on is taken, and nothing twice', async (t) => {
  const place = folder(t);
  const file = join(place, 'captions.jsonl');
  const line = (code, time) => `${JSON.stringify({ timestamp: time, level: 'INFO', fields: { code } })}\n`;
  const heard = [];
  const follow = () => new Follow(place, 'captions', join(place, 'mark'), ({ fields }) => heard.push(fields.code));
  writeFileSync(file, line('old', '2026-01-01T00:00:00.000000Z'));
  await follow().look();
  assert.deepEqual(heard, []);
  // Two of the same millisecond.
  appendFileSync(file, line('one', '2099-01-01T00:00:00.000001Z') + line('two', '2099-01-01T00:00:00.000002Z'));
  await follow().look();
  await follow().look();
  assert.deepEqual(heard, ['one', 'two']);
});

test('a file that made room for another is read to its end', async (t) => {
  const place = folder(t);
  const file = join(place, 'captions.jsonl');
  const line = (code, second) => `${JSON.stringify({ timestamp: `2099-01-01T00:00:0${second}.000001Z`, level: 'WARN', fields: { code } })}\n`;
  const heard = [];
  const follow = () => new Follow(place, 'captions', join(place, 'mark'), ({ fields }) => heard.push(fields.code));
  const one = follow();
  writeFileSync(file, line('a', 1) + line('b', 2) + line('c', 3).slice(0, 20));
  await one.look();
  appendFileSync(file, line('c', 3).slice(20));
  await one.look();
  appendFileSync(file, line('d', 4));
  renameSync(file, join(place, 'captions.1.jsonl'));
  writeFileSync(file, line('e', 5));
  await one.look();
  await one.look();
  // The app starts again.
  appendFileSync(file, `not a line\n${line('f', 6)}`);
  await follow().look();
  assert.deepEqual(heard, ['a', 'b', 'c', 'd', 'e', 'f']);
});

test('nothing is kept for the server while the owner wants none sent', async (t) => {
  const { CentralLog } = await ofScripts('src/main/logs/central.ts');
  const central = new CentralLog(folder(t), '1');
  const settings = { send_logs: false, log_level: 'warn', log_keep_mb: 50 };
  central.settings = () => settings;
  const own = (level) => central.own({ timestamp: at, level, fields: { code: 'app_started' } });
  own('ERROR');
  assert.deepEqual(central.view, { on: false, level: 'warn', keep_mb: 50, state: 'waiting', waiting_bytes: 0, lost: 0, refused: 0, arrives: false });
  settings.send_logs = true;
  own('INFO');
  assert.equal(central.view.waiting_bytes, 0);
  own('WARN');
  assert.ok(central.view.waiting_bytes > 100);
  central.close();
});
