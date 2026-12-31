// Words, numbers, times, and use from another folder.
import assert from 'node:assert/strict';
import { cp, mkdtemp, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';

const at = (path) => fileURLToPath(new URL(`../${path}`, import.meta.url));
let dir;
let words;
let language;
let say;
let situations;
let format;
let profiles;
before(async () => {
  dir = await mkdtemp(join(tmpdir(), 'muselens-ui-'));
  await build({
    entryPoints: [at('src/words/words.ts'), at('src/words/format.ts'), at('src/words/language.ts'), at('src/words/say.ts'), at('src/words/situations.ts'), at('src/profiles/manage-profiles/words.ts')],
    entryNames: '[dir]/[name]',
    outbase: at('src'),
    outdir: dir,
    bundle: true,
    format: 'esm',
    // One language for all of them, as in a program.
    splitting: true,
    outExtension: { '.js': '.mjs' },
  });
  words = await import(join(dir, 'words/words.mjs'));
  language = await import(join(dir, 'words/language.mjs'));
  ({ say } = await import(join(dir, 'words/say.mjs')));
  situations = await import(join(dir, 'words/situations.mjs'));
  format = await import(join(dir, 'words/format.mjs'));
  profiles = await import(join(dir, 'profiles/manage-profiles/words.mjs'));
});
after(() => rm(dir, { recursive: true, force: true }));

test('every state says what happened and what the program does, without codes', () => {
  const states = [
    'too_many_requests',
    'refused_elsewhere',
    'pace',
    'pace_day',
    'rest',
    'network',
    'server_away',
    'engine_again',
    'engine_silent',
    'engine_ended',
    'page_again',
    'page_ended',
    'storage_lost',
    'storage_away',
    'sign_in',
    'check_screen',
    'page_language',
    'restricted',
    'paused',
    'stopped',
    'other_computer',
    'no_caption_computer',
    'captions_no_server',
    'captions_not_started',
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
  const own = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  for (const [platform, told] of [['MacIntel', /Mac의 시스템 설정/], ['Win32', /이 PC/]]) {
    Object.defineProperty(globalThis, 'navigator', { value: { platform }, configurable: true });
    assert.match(words.situation('captions_no_server').youCan, told);
  }
  if (own) Object.defineProperty(globalThis, 'navigator', own);
  else delete globalThis.navigator;
  const now = new Date(2026, 11, 27, 1, 0);
  assert.match(words.situation('pace', new Date(2026, 11, 27, 7, 20), now).doing, /^07:20에 /);
  const wait = (hours) => words.paceWait('limit', new Date(now.getTime() + hours * 3_600_000), now);
  assert.equal(wait(1).title, words.situation('pace').title);
  assert.equal(wait(25).title, '하루에 받을 양을 다 받아 앱이 쉬는 중입니다');
  assert.match(wait(25).doing, /내일 02:00에 자동으로 이어서/);
  // The server knows which limit it is, however little of it is left.
  const soon = (limit) => words.paceWait('limit', new Date(now.getTime() + 40 * 60_000), now, limit).title;
  assert.equal(soon('day'), words.situation('pace_day').title);
  assert.equal(soon('day_lowered'), words.situation('pace_day_lowered').title);
  assert.equal(soon('hours'), words.situation('hours').title);
  assert.equal(soon(), words.situation('pace').title);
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
  const short = (...day) => format.shortDate(new Date(...day), now);
  assert.deepEqual([short(2026, 11, 27), short(2026, 11, 26, 23), short(2026, 11, 24), short(2025, 10, 1)], ['오늘', '어제', '12월 24일', '2025년 11월']);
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

test('a problem that this page does not know yet has words too', () => {
  const said = words.serverProblem({ kind: 'from_a_newer_server', username: null, count: 3, at: null });
  assert.equal(said.title, '서버에 문제가 있습니다');
  assert.match(said.text, /새로 고치면/);
  const told = { label: '겹친 사진', title: '{who} 사진이 겹칩니다', text: '{count}장을 살펴봐 주세요.' };
  assert.deepEqual(words.serverProblem({ kind: 'from_a_newer_server', username: null, count: 3000, at: null, said: told }), { title: '사진이 겹칩니다', text: '3,000장을 살펴봐 주세요.' });
  assert.equal(words.waiting('of_a_newer_server').label, '기다리는 중');
  assert.ok(words.paceWait('of_a_newer_server').title);
  assert.match(words.serverProblem({ kind: 'work_stuck', username: null, count: 3, at: null }).text, /^3장/);
});

test('an account is read from what was pasted as the server does, and the address of a post becomes no profile', async () => {
  const { accountName, nameTrouble, pasted } = profiles;
  const { names, addresses, neither } = JSON.parse(await readFile(at('../server/crates/core/src/account-names.json'), 'utf8'));
  for (const [written, name] of names) {
    assert.equal(accountName(written), name);
    assert.equal(nameTrouble(written, true), undefined, written);
  }
  for (const address of addresses) {
    assert.equal(accountName(address), '');
    assert.equal(pasted(address), address, 'the owner still sees what was pasted');
    assert.match(nameTrouble(address, false), /프로필의 주소가 아닙니다/);
  }
  for (const written of neither) assert.match(nameTrouble(written, true), /영문, 숫자/, written);
  assert.equal(nameTrouble('이름', false), undefined, 'not while it is still typed');
});

const HANGUL = /[가-힣]/;
const sources = async () => {
  const files = (await readdir(at('src'), { recursive: true })).filter((file) => /\.tsx?$/.test(file));
  return Promise.all(files.map(async (file) => ({ file, text: await readFile(at(`src/${file}`), 'utf8') })));
};
const strings = (value) => (typeof value === 'string' ? [value] : value && typeof value === 'object' ? Object.values(value).flatMap(strings) : []);

test('each language says the same phrase with its values and its number', (t) => {
  t.after(() => language.speak('ko'));
  const photos = (count) => say('{count} photo saved|{count} photos saved', { count });
  assert.equal(photos(1), '저장 1장');
  language.speak('en');
  assert.deepEqual([photos(0), photos(1), photos('1,200')], ['0 photos saved', '1 photo saved', '1,200 photos saved']);
  assert.equal(say('{what}: {count}', { what: '{count}', count: 2 }), '{count}: 2', 'a value is never read as a phrase');
});

test('a table of words follows the language', (t) => {
  t.after(() => language.speak('ko'));
  const tables = ['SITUATIONS', 'REFUSALS', 'STARTS', 'TRIALS', 'UNREAD', 'WAITS', 'NEWS', 'PROBLEMS', 'SKIPS', 'UNWRITTEN', 'NEXT_TRIES', 'PARTS'];
  for (const name of tables) assert.deepEqual(strings(situations[name]).filter((text) => text.includes(' ') && !HANGUL.test(text)), [], `${name} has words that nobody translated`);
  language.speak('en');
  for (const name of tables) assert.deepEqual(strings(situations[name]).filter((text) => HANGUL.test(text)), [], name);
});

test('the catalog has what the code says, and nothing else', async () => {
  const catalog = JSON.parse(await readFile(at('src/words/ko.json'), 'utf8'));
  const code = await sources();
  const korean = code.flatMap(({ file, text }) => text.split('\n').filter((line) => HANGUL.test(line.replace(/\/\/.*|\/?\*.*/, ''))).map((line) => `${file}: ${line.trim()}`));
  assert.deepEqual(korean, [], 'Korean belongs into ko.json');
  const all = code.map(({ text }) => text).join('\n').replaceAll("\\'", "'");
  assert.deepEqual(Object.keys(catalog).filter((phrase) => !all.includes(phrase)), [], 'nothing says these');
  const names = (phrase) => [...new Set(phrase.match(/\{\w+\}/g))].sort();
  for (const [phrase, said] of Object.entries(catalog)) assert.deepEqual(names(said), names(phrase), phrase);
});

test('what is new in a version is told in the language, or in Korean when nothing else was written', (t) => {
  t.after(() => language.speak('ko'));
  const both = { notes: ['빨라짐'], notes_en: ['Faster'] };
  assert.equal(language.notesOf(both), both.notes);
  language.speak('en');
  assert.equal(language.notesOf(both), both.notes_en);
  for (const notes_en of [undefined, []]) assert.equal(language.notesOf({ notes: both.notes, notes_en }), both.notes);
});
