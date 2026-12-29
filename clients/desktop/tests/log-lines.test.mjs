import assert from 'node:assert/strict';
import { appendFileSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { ofScripts } from './host/system.mjs';

const { LINE_BYTES, cut, lineOf } = await ofScripts('src/main/logs/line.ts');
const { frameLine, panicLine } = await ofScripts('src/main/logs/engine-line.ts');
const { Outbox } = await ofScripts('src/main/logs/outbox.ts');
const { Sender } = await ofScripts('src/main/logs/sender.ts');

function folder(t) {
  const at = mkdtempSync(join(tmpdir(), 'lines-'));
  t.after(() => rmSync(at, { recursive: true, force: true }));
  return join(at, 'outbox');
}
const line = (event, level = 'info', more = {}) => lineOf({ level, service: 'muselens-engine', version: '1', event, ...more });
const events = (batch) => batch?.lines.map(({ event }) => event);
const frame = (more = {}) => ({ v: 1, type: 'trace', stage: 'server', event: 'end', level: 'info', context: {}, facts: {}, ...more });

test('a step of the engine becomes a line with the common names', () => {
  const job = '6f9b7f44-8b2f-4e6e-9a45-0a4b9e7c2f10';
  const { id, timestamp, ...told } = frameLine(
    frame({ event: 'fail', level: 'warning', duration_ms: 12, context: { job_id: job, mutation_id: job, profile: 'demo_haru', slide: 2, request_id: 7 }, facts: { http_status: 503, kind: 'processing', outcome: 'failed' } }),
    'engine',
    '0.00.26',
  );
  assert.match(id, /^[0-9a-f-]{36}$/);
  assert.equal(new Date(timestamp).toISOString(), timestamp);
  assert.deepEqual(told, {
    level: 'warn', service: 'muselens-engine', version: '0.00.26', event: 'server_fail', trace_id: job, request_id: job, duration_ms: 12, status_code: 503,
    error_type: 'processing', fields: { profile: 'demo_haru', slide: 2, kind: 'processing', outcome: 'failed', page_request: 7 },
  });
});

test('what only begins and what the page is asked all the time are details', () => {
  assert.equal(frameLine(frame({ event: 'begin' }), 'engine', '1').level, 'debug');
  assert.equal(frameLine(frame({ stage: 'browser' }), 'app', '1').level, 'debug');
  assert.equal(frameLine(frame({ stage: 'browser', event: 'fail', level: 'warning' }), 'app', '1').level, 'warn');
  assert.equal(panicLine('engine/src/app/pipe.rs:7', 'main', '1').stack_trace, 'engine/src/app/pipe.rs:7');
});

test('a long line is cut between letters and says so', () => {
  assert.equal(cut('가나다', 7), '가나');
  for (const message of ['가'.repeat(9000), '"\n'.repeat(9000)]) {
    const long = line('long', 'error', { message, stack_trace: 'a.rs:1 '.repeat(2000), fields: { photos: 3 } });
    assert.ok(Buffer.byteLength(JSON.stringify(long)) <= LINE_BYTES);
    assert.deepEqual(long.fields, { photos: 3, truncated: true });
    assert.ok(message.startsWith(long.message) && long.message.length > 500);
  }
});

test('lines wait on the disk until the server has them, errors first', async (t) => {
  const at = folder(t);
  const box = new Outbox(at);
  for (const event of ['one', 'two']) box.add(line(event));
  box.add(line('hidden', 'debug'));
  box.add(line('bad', 'error'));
  await box.flush();
  // The next start finds them, too.
  const again = new Outbox(at);
  const first = await again.next();
  assert.deepEqual([events(first), first.more], [['bad'], true]);
  again.later();
  const repeated = await again.next();
  assert.deepEqual(repeated.lines, first.lines, 'the same line keeps its id');
  await again.sent(repeated);
  // What comes now waits for the next round, or there would be a request every second.
  again.add(line('worse', 'error'));
  await again.flush();
  await again.sent(await again.next());
  const last = await again.next();
  assert.deepEqual([events(last), last.more], [['one', 'two'], false]);
  await again.sent(last);
  assert.equal(await again.next(), undefined);
  assert.deepEqual(readdirSync(at), []);
});

test('without room the oldest details go first and are counted', async (t) => {
  const at = folder(t);
  const box = new Outbox(at, 600 * 1024);
  box.add(line('bad', 'error'));
  const text = 'x'.repeat(1000);
  for (let number = 0; number < 2000; number++) {
    box.add(line(`n${number}`, 'info', { message: text }));
    if (number % 100 === 99) await box.flush();
  }
  assert.ok(box.state.bytes <= 600 * 1024);
  const { lost } = box.state;
  assert.ok(lost > 1000);
  const seen = [];
  const again = new Outbox(at);
  for (let batch; (batch = await again.next()); await again.sent(batch)) {
    assert.ok(Buffer.byteLength(JSON.stringify({ lines: batch.lines, dropped: batch.dropped })) <= 256 * 1024);
    seen.push(...events(batch));
    assert.equal(batch.dropped, seen.length === 1 ? lost : 0, 'told once, also after a new start');
  }
  assert.equal(seen[0], 'bad');
  assert.deepEqual(seen.slice(1), Array.from({ length: 2000 - lost }, (_, i) => `n${lost + i}`));
});

test('a full disk, a cut line and a folder that is none cost only lines', async (t) => {
  const at = folder(t);
  writeFileSync(at, 'a file');
  const box = new Outbox(at);
  box.add(line('one'));
  await box.flush();
  assert.equal(box.state.lost, 1);
  assert.equal(await box.next(), undefined);
  rmSync(at);
  box.add(line('two'));
  await box.flush();
  const [name] = readdirSync(at).filter((one) => one.endsWith('.jsonl'));
  appendFileSync(join(at, name), '{"id":"cut');
  const again = new Outbox(at);
  for (const _ of [1, 2]) {
    const batch = await again.next();
    assert.deepEqual([events(batch), batch.dropped], [['two'], 2]);
    again.later();
  }
  await again.refused(await again.next());
  assert.equal(again.state.lost, 3);
  assert.equal(readFileSync(join(at, 'lost'), 'utf8'), '3');
});

test('what is in memory when the app ends is there at the next start', async (t) => {
  const at = folder(t);
  const box = new Outbox(at);
  box.add(line('last'));
  box.close();
  assert.deepEqual(events(await new Outbox(at).next()), ['last']);
});

test('a disk that hangs costs no memory without end', () => {
  const box = new Outbox('/nowhere');
  box.flush = () => new Promise(() => undefined);
  for (let number = 0; number < 3000; number++) box.add(line('much', 'info', { message: 'x'.repeat(1000) }));
  assert.ok(box.state.bytes <= 1024 * 1024 && box.state.lost > 1500);
});

test('it asks less often without an answer, and drops only what is never taken', async (t) => {
  const box = new Outbox(folder(t));
  let answer = { status: 0 };
  const asked = [];
  const sender = new Sender(box, async (request) => {
    asked.push(request);
    if (answer instanceof Error) throw answer;
    return answer;
  });
  assert.equal(await sender.once(), 30_000);
  assert.equal(asked.length, 0, 'nothing waits');
  box.add(line('one'));
  const waits = [];
  for (const next of [{ status: 0 }, { status: 401 }, { status: 503 }, new Error('no'), { status: 429 }, { status: 200, body: null }]) {
    answer = next;
    waits.push((await sender.once()) / 1000);
  }
  assert.deepEqual(waits, [30, 60, 120, 240, 480, 600]);
  answer = { status: 404 };
  assert.equal(await sender.once(), 30 * 60_000);
  assert.equal(sender.state, 'old_server');
  answer = { status: 200, body: { accepted: 1, refused: 0 } };
  assert.equal(await sender.once(), 30_000);
  assert.deepEqual([asked[0].method, asked[0].path, events(asked.at(-1).body)], ['POST', '/logs', ['one']]);
  assert.equal(sender.arrives, false, 'only the server has it');
  answer = { status: 200, body: { accepted: 1, refused: 0, arrives: true } };
  box.add(line('two'));
  await sender.once();
  assert.equal(sender.arrives, true);
  answer = { status: 503 };
  box.add(line('three'));
  await sender.once();
  assert.equal(sender.arrives, false, 'the way is cut');
  answer = { status: 200, body: { accepted: 1, refused: 0, arrives: true } };
  await sender.once();
  assert.equal(sender.arrives, true);
  answer = { status: 200, body: { accepted: 0, refused: 1, arrives: true } };
  box.add(line('not a line for this server'));
  await sender.once();
  assert.deepEqual([sender.refused, sender.arrives], [1, false], 'this computer keeps what is refused');
  box.add(line('bad'));
  answer = { status: 413 };
  assert.equal(await sender.once(), 30_000);
  answer = { status: 200, body: { accepted: 1, refused: 0 } };
  box.add(line('good'));
  await sender.once();
  assert.deepEqual([events(asked.at(-1).body), asked.at(-1).body.dropped], [['good'], 1]);
});
