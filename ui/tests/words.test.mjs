// Words, numbers, times, and use from another folder.
import assert from 'node:assert/strict';
import { cp, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const at = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
let dir;
let words;
let format;
before(async () => {
  dir = await mkdtemp(join(tmpdir(), 'muselens-ui-'));
  await build({
    entryPoints: [at('src/words.ts'), at('src/format.ts')],
    outdir: dir,
    bundle: true,
    format: 'esm',
    outExtension: { '.js': '.mjs' },
  });
  words = await import(join(dir, 'words.mjs'));
  format = await import(join(dir, 'format.mjs'));
});
after(() => rm(dir, { recursive: true, force: true }));

test('every state says what happened and what the program does, without codes', () => {
  const states = [
    'too_many_requests',
    'pace',
    'pace_day',
    'rest',
    'network',
    'server_away',
    'storage_away',
    'sign_in',
    'check_screen',
    'restricted',
    'paused',
    'stopped',
    'other_computer',
    'no_caption_computer',
    'captions_no_server',
    'captions_no_ollama',
    'captions_no_model',
    'captions_setup_failed',
    'update_required',
    'updating',
    'gave_up',
    'detector_broken',
    'cancelled',
  ];
  for (const state of states) {
    const said = words.situation(state);
    assert.ok(said.title && said.doing, state);
    assert.doesNotMatch(`${said.title} ${said.doing} ${said.youCan ?? ''}`, /_|undefined|429/);
  }
  const now = new Date(2026, 11, 27, 1, 0);
  assert.match(words.situation('pace', new Date(2026, 11, 27, 7, 20), now).doing, /^07:20에 /);
  const wait = (hours) => words.paceWait('limit', new Date(now.getTime() + hours * 3_600_000), now);
  assert.equal(wait(1).title, words.situation('pace').title);
  assert.equal(wait(25).title, '오늘 받을 만큼 받았습니다');
  assert.match(wait(25).doing, /내일 02:00에 자동으로 이어서/);
});

test('an unknown request code gets honest words and is never shown', () => {
  for (const code of ['some_new_code', 'toString', '__proto__', '']) {
    const said = words.requestProblem(code);
    assert.equal(said.title, '요청을 처리하지 못했습니다');
    assert.ok(!code || !JSON.stringify(said).includes(code));
  }
  assert.notEqual(words.requestProblem('state_changed').title, '요청을 처리하지 못했습니다');
});

test('numbers and times', () => {
  const now = new Date(2026, 11, 27, 1, 30);
  assert.equal(format.count(12482), '12,482');
  assert.equal(format.secondsPerPhoto(2.84), '한 장에 2.8초');
  assert.equal(format.until(new Date(2026, 11, 27, 7, 20), now), '07:20');
  assert.equal(format.until(new Date(2026, 11, 28, 0, 5), now), '내일 00:05');
  assert.equal(format.until(new Date(2027, 0, 3, 7, 20), now), '1월 3일 07:20');
  assert.equal(format.ago(new Date(2026, 11, 27, 1, 29, 30), now), '방금');
  assert.equal(format.ago(new Date(2026, 11, 27, 1, 0), now), '30분 전');
  assert.equal(format.ago(new Date(2026, 11, 26, 23, 0), now), '어제');
  assert.equal(format.ago(new Date(2026, 11, 24, 12, 0), now), '3일 전');
  assert.equal(format.ago(new Date(2026, 10, 1), now), '2026년 11월 1일');
});

test('a program in another folder gets one React, its own', async () => {
  const program = await mkdtemp(join(tmpdir(), 'muselens-ui-program-'));
  try {
    for (const name of ['react', 'react-dom', 'scheduler'])
      await cp(at(`node_modules/${name}`), join(program, 'node_modules', name), { recursive: true });
    const entry = join(program, 'main.tsx');
    await writeFile(
      entry,
      `import { createRoot } from 'react-dom/client';
       import { Button } from ${JSON.stringify(at('src/index'))};
       createRoot(document.body).render(<Button>x</Button>);`,
    );
    const built = await build({
      entryPoints: [entry],
      bundle: true,
      write: false,
      metafile: true,
      jsx: 'automatic',
      alias: {
        react: join(program, 'node_modules/react'),
        'react-dom': join(program, 'node_modules/react-dom'),
      },
      absWorkingDir: program,
    });
    const reacts = Object.keys(built.metafile.inputs).filter((path) =>
      /node_modules\/react\/cjs\/react\.[a-z]+\.js$/.test(path),
    );
    assert.equal(reacts.length, 1, reacts.join());
    assert.ok(reacts[0].startsWith('node_modules/'));
  } finally {
    await rm(program, { recursive: true, force: true });
  }
});

test('every waiting reason of the server has its own words and no code', () => {
  const reasons = [
    'archive_unavailable',
    'profile_off',
    'rate_limited',
    'signed_out',
    'restricted',
    'paused',
    'saving',
    'computer_not_answering',
    'scheduled',
    'waiting_for_computer',
  ];
  const now = new Date(2026, 11, 27, 1, 30);
  for (const reason of reasons)
    for (const when of [undefined, new Date(2026, 11, 27, 7, 20)]) {
      const said = words.waiting(reason, when, now);
      assert.ok(said.label && said.title && said.doing, reason);
      assert.doesNotMatch(Object.values(said).join(' '), /_|undefined/, reason);
    }
  assert.equal(words.waiting('rate_limited', new Date(2026, 11, 27, 7, 20), now).label, '요청 제한, 07:20에 재개');
  for (const code of ['profile_changed', 'profile_exists', 'folder_taken', 'folder_retained', 'profile_archived', 'too_many_streams'])
    assert.notEqual(words.requestProblem(code).title, words.requestProblem('no_such_code').title, code);
});

test('every pace wait has words', () => {
  for (const reason of ['limit', 'rest', 'slow_down', 'stopped']) {
    const said = words.paceWait(reason);
    assert.ok(said.title && said.doing, reason);
    assert.doesNotMatch(Object.values(said).join(' '), /_|undefined/, reason);
  }
});
