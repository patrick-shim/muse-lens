// The settings between the app and the server, with a server that is invented but keeps the
// rules of the real one, which `muselens-postgres/tests/app_settings.rs` checks.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { APP_SETTINGS } from '../../../server/generated/app-settings.ts';
import { AppSettings, keptLanguage, settingsBefore, shown } from '../out/test/app-settings.mjs';

function folder(t) {
  const at = mkdtempSync(join(tmpdir(), 'settings-'));
  t.after(() => rmSync(at, { recursive: true, force: true }));
  return at;
}

/** `lose`: takes the change, and the answer never arrives. */
class Server {
  own = {};
  all = {};
  taken = new Set();
  asked = [];
  computer = 'one';
  away = false;
  lose = false;
  known = Object.keys(APP_SETTINGS);
  ask = async (request) => {
    if (this.away) return { status: 0 };
    this.asked.push(request);
    await this.slow?.();
    const refused = [];
    for (const [name, { request_id, value }] of Object.entries(request.body?.settings ?? {})) {
      if (!this.known.includes(name)) {
        refused.push(name);
        continue;
      }
      if (!this.taken.has(request_id) && !(request.body.first && (name in this.own || this.held(name).value === value))) this.own[name] = value;
      this.taken.add(request_id);
    }
    if (this.lose) return { status: 0 };
    return { status: 200, body: { computer: this.computer, settings: Object.fromEntries(this.known.map((name) => [name, this.held(name)])), refused } };
  };
  held(name) {
    if (name in this.own) return { value: this.own[name], from: 'computer' };
    if (name in this.all) return { value: this.all[name], from: 'all' };
    return { value: name === 'language' ? 'ko' : APP_SETTINGS[name].default, from: 'default' };
  }
}

test('it starts with the defaults and takes what the server says', async (t) => {
  const file = join(folder(t), 'settings.json');
  const server = new Server();
  const settings = new AppSettings(file, server.ask);
  assert.deepEqual(shown(settings.values), { theme: 'system', language: 'ko', autoResume: true, notify: true, ticker: true, startMinimized: true, autoMinimize: 1, detailedTracing: false });
  const seen = [];
  settings.changed = (names) => seen.push(names);
  await settings.connected();
  assert.deepEqual([seen, server.own], [[], {}]);
  server.all.theme = 'dark';
  server.own.auto_minimize = 5;
  await settings.sync();
  assert.deepEqual(seen, [['auto_minimize', 'theme']]);
  // With the server away it works from what it last had.
  server.away = true;
  const again = new AppSettings(file, server.ask);
  await again.connected();
  assert.deepEqual([again.values.theme, again.values.auto_minimize], ['dark', 5]);
});

test('a new app waits for the settings of its server before its first work, and only then', async (t) => {
  const file = join(folder(t), 'settings.json');
  const server = new Server();
  server.all.limit_rest_hours = 24;
  let go;
  server.slow = () => new Promise((done) => (go = done));
  const settings = new AppSettings(file, server.ask);
  void settings.connected();
  let begun = false;
  const first = settings.received().then(() => (begun = true));
  await new Promise((done) => setTimeout(done, 20));
  assert.equal(begun, false);
  go();
  await first;
  assert.deepEqual([settings.values.limit_rest_hours, server.asked.length], [24, 1]);
  // They are kept, so nothing is asked before the next work, nor after the next start.
  await settings.received();
  await new AppSettings(file, server.ask).received();
  assert.equal(server.asked.length, 1);
});

test('without the settings of its server a new app does not begin, and asks until they come', async (t) => {
  const file = join(folder(t), 'settings.json');
  const server = new Server();
  server.all.limit_rest_hours = 24;
  server.away = true;
  const settings = new AppSettings(file, server.ask);
  assert.equal(await settings.received({ most: 30, pause: 5 }), false);
  // One question that is never answered does not hold it for ever.
  assert.equal(await new AppSettings(undefined, () => new Promise(() => undefined)).received({ most: 20 }), false);
  // The owner thought better of it.
  let wanted = 3;
  assert.equal(await settings.received({ holds: () => wanted-- > 0, pause: 1 }), false);
  let late = 0;
  assert.equal(await settings.received({ pause: 1, late: () => (server.away = ++late < 3) }), true);
  assert.deepEqual([late, settings.values.limit_rest_hours], [3, 24]);
  // Later it works from what it has, also when it starts while the server is away.
  server.away = true;
  assert.equal(await new AppSettings(file, server.ask).received({ most: 0 }), true);
  // A server from before the settings has none to wait for.
  assert.equal(await new AppSettings(undefined, async () => ({ status: 404 })).received(), true);
});

test('an app that is connected to another server waits for the settings of that one', async (t) => {
  const file = join(folder(t), 'settings.json');
  const [before, after] = [new Server(), new Server()];
  after.computer = 'two';
  after.all.limit_rest_hours = 24;
  let server = before;
  let go;
  const settings = new AppSettings(file, (request) => server.ask(request));
  await settings.connected();
  before.slow = () => new Promise((done) => (go = done));
  const asked = settings.sync();
  await new Promise((done) => setTimeout(done, 5));
  settings.connects();
  // The answer to what was asked before says nothing about the new one.
  go();
  await asked;
  server = after;
  after.away = true;
  assert.equal(await settings.received({ most: 10, pause: 2 }), false);
  // Nor after a restart in between.
  const again = new AppSettings(file, (request) => server.ask(request));
  assert.equal(await again.received({ most: 10, pause: 2 }), false);
  after.away = false;
  assert.equal(await again.received(), true);
  assert.equal(again.values.limit_rest_hours, 24);
  assert.equal(await new AppSettings(file, (request) => server.ask(request)).received({ most: 0 }), true);
});

test('a change counts at once, and is sent when the server is there again', async (t) => {
  const file = join(folder(t), 'settings.json');
  const server = new Server();
  const settings = new AppSettings(file, server.ask);
  await settings.connected();
  server.away = true;
  settings.change('theme', 'light');
  settings.change('theme', 'dark');
  await settings.sync();
  assert.equal(settings.values.theme, 'dark');
  // The app was closed meanwhile.
  server.away = false;
  const again = new AppSettings(file, server.ask);
  assert.equal(again.values.theme, 'dark');
  await again.connected();
  assert.deepEqual(server.own, { theme: 'dark' });
  server.asked = [];
  await again.sync();
  assert.deepEqual(server.asked, [{ method: 'GET', path: '/settings' }]);
});

test('a lost answer does not bring back what was changed since', async () => {
  const server = new Server();
  const settings = new AppSettings(undefined, server.ask);
  await settings.connected();
  server.lose = true;
  settings.change('theme', 'dark');
  await settings.sync();
  assert.equal(server.own.theme, 'dark');
  server.lose = false;
  server.own.theme = 'light';
  await settings.sync();
  assert.deepEqual([server.own.theme, settings.values.theme], ['light', 'light']);
});

test('a change while an answer is on its way is not overwritten by it', async () => {
  const server = new Server();
  const settings = new AppSettings(undefined, server.ask);
  assert.equal(settings.met, false);
  await settings.connected();
  assert.equal(settings.met, true);
  settings.change('theme', 'dark');
  server.slow = async () => {
    server.slow = undefined;
    settings.change('theme', 'light');
    void settings.sync();
  };
  await settings.sync();
  assert.deepEqual([settings.values.theme, server.own.theme], ['light', 'light']);
});

test('what the two files before had comes along once, and only what is no default', async (t) => {
  const at = folder(t);
  const [own, host, file] = ['app-settings.json', 'preferences.json', 'settings.json'].map((name) => join(at, name));
  writeFileSync(own, JSON.stringify({ autoResume: true, notify: true, autoMinimize: 3, working: true, names: {} }));
  writeFileSync(host, JSON.stringify({ theme: 'dark', extensiveTracing: true, bootstrapPath: '/x' }));
  const earlier = () => settingsBefore(own, host);
  const server = new Server();
  server.all.notify = false;
  server.own.auto_minimize = 5;
  const settings = new AppSettings(file, server.ask, earlier);
  assert.deepEqual([settings.values.auto_resume, settings.values.theme, settings.values.detailed_tracing], [true, 'dark', true]);
  await settings.connected();
  // The value for all computers reaches it, and what was set for this one stays.
  assert.deepEqual([settings.values.notify, settings.values.auto_minimize], [false, 5]);
  // What is the default now is no choice any more.
  assert.deepEqual(server.own, { theme: 'dark', detailed_tracing: true, auto_minimize: 5 });
  writeFileSync(own, JSON.stringify({ autoResume: false }));
  assert.equal(new AppSettings(file, server.ask, earlier).values.auto_resume, true);
  // Off was what those versions began with, and nobody chose it.
  const began = new AppSettings(undefined, new Server().ask, earlier);
  await began.connected();
  assert.equal(began.values.auto_resume, true);
  for (const broken of ['', '7', '{"theme":3}']) {
    writeFileSync(host, broken);
    assert.equal(new AppSettings(undefined, server.ask, earlier).values.theme, 'system');
  }
  rmSync(host);
  assert.equal(new AppSettings(undefined, server.ask, earlier).values.theme, 'system');
});

test('a computer that is connected anew brings its settings along', async () => {
  const server = new Server();
  const settings = new AppSettings(undefined, server.ask);
  await settings.connected();
  settings.change('theme', 'dark');
  await settings.sync();
  Object.assign(server, { computer: 'two', own: {}, asked: [] });
  // Until it could tell them it gives up nothing.
  const { ask } = server;
  let asked = 0;
  server.ask = async (request) => ((asked += 1) === 2 ? { status: 0 } : ask(request));
  const other = settings;
  Object.defineProperty(other, 'ask', { value: (request) => server.ask(request) });
  await other.connected();
  assert.equal(other.values.theme, 'dark');
  await other.sync();
  assert.deepEqual([server.own, other.values.theme], [{ theme: 'dark' }, 'dark']);
  assert.equal(server.asked.at(-1).body.first, true);
});

test('a change while the app is being connected anew is the newest', async () => {
  const server = new Server();
  const settings = new AppSettings(undefined, server.ask);
  await settings.connected();
  settings.change('notify', false);
  await settings.sync();
  Object.assign(server, { computer: 'two', own: { theme: 'dark' } });
  settings.change('theme', 'dark');
  server.slow = async () => {
    server.slow = undefined;
    settings.change('theme', 'light');
    void settings.sync();
  };
  await settings.connected();
  assert.deepEqual([settings.values.theme, server.own], ['light', { theme: 'light', notify: false }]);
});

test('an older server and an older app keep what they do not know', async (t) => {
  const said = [];
  t.mock.method(console, 'error', (...what) => said.push(what.join(' ')));
  const file = join(folder(t), 'settings.json');
  const server = new Server();
  server.known = server.known.filter((name) => name !== 'ticker');
  const settings = new AppSettings(file, server.ask);
  await settings.connected();
  settings.change('ticker', false);
  settings.change('theme', 'dark');
  await settings.sync();
  assert.deepEqual([settings.values.ticker, server.own, settings.behind], [false, { theme: 'dark' }, true]);
  // It is not sent again and again, only to the next server.
  server.asked = [];
  await settings.sync();
  assert.equal(server.asked[0].method, 'GET');
  // It was renewed, and this app never saw it away.
  server.known.push('ticker');
  await settings.sync();
  assert.deepEqual([server.own, settings.behind], [{ theme: 'dark', ticker: false }, false]);
  // A later server.
  server.known.push('later');
  server.held = (name) => (name === 'later' ? { value: [1], from: 'all' } : { value: name === 'theme' ? 'sepia' : Server.prototype.held.call(server, name).value, from: 'computer' });
  await settings.sync();
  await settings.sync();
  assert.equal(settings.values.theme, 'dark');
  assert.equal(said.length, 1);
  // One from before there were settings, and an answer that is none.
  for (const reply of [{ status: 404, body: { code: 'not_found' } }, { status: 200, body: null }, { status: 200, body: { settings: {} } }, { status: 401 }]) {
    const alone = new AppSettings(undefined, async () => reply);
    alone.change('notify', false);
    await alone.connected();
    assert.deepEqual([alone.values.notify, alone.behind], [false, reply.status === 404]);
  }
});

test('a value that only a server gives is checked by its kind', async () => {
  const server = new Server();
  const settings = new AppSettings(undefined, server.ask);
  const from = (name, value) => {
    server.held = (one) => (one === name ? { value, from: 'all' } : Server.prototype.held.call(server, one));
    return settings.sync();
  };
  const said = console.error;
  console.error = () => undefined;
  try {
    for (const [name, good, bad] of [
      ['ollama_address', 'http://127.0.0.1:12000', ['http://192.168.0.10:11434', 'http://127.0.0.1:12000/', 'x', 1]],
      ['caption_model', 'other:8b', ['a b', '', null]],
      ['limit_rest_hours', 24, [1, '24']],
    ]) {
      await from(name, good);
      assert.equal(settings.values[name], good);
      for (const value of bad) {
        await from(name, value);
        assert.equal(settings.values[name], good);
      }
    }
  } finally {
    console.error = said;
  }
});

test('a file of another shape costs only what is wrong in it', (t) => {
  const file = join(folder(t), 'settings.json');
  const right = { value: 'dark', own: true };
  for (const settings of [{ theme: right, ticker: 3, notify: { value: 'no' }, later: right }, { theme: right }]) {
    writeFileSync(file, JSON.stringify({ settings, unsent: [1], computer: 3 }));
    const { values } = new AppSettings(file);
    assert.deepEqual([values.theme, values.ticker, values.notify], ['dark', true, true]);
  }
  const settings = new AppSettings(file);
  settings.change('notify', false);
  assert.equal(JSON.parse(readFileSync(file, 'utf8')).unsent.notify.value, false);
});

test('two and four apps end with what the server has, whatever got lost', async () => {
  for (const many of [2, 4]) {
    const server = new Server();
    const apps = Array.from({ length: many }, () => new AppSettings(undefined, (request) => server.ask(request)));
    await Promise.all(apps.map((one) => one.connected()));
    for (let step = 0; step < 60; step += 1) {
      server.away = step % 7 === 3;
      server.lose = step % 5 === 2;
      const one = apps[step % many];
      one.change('auto_minimize', [0, 1, 3, 5][step % 4]);
      one.change('ticker', step % 3 === 0);
      await Promise.all([one.sync(), apps[(step + 1) % many].sync()]);
    }
    Object.assign(server, { away: false, lose: false });
    for (const one of [...apps, ...apps]) await one.connected();
    for (const one of apps) assert.deepEqual([one.values.auto_minimize, one.values.ticker], [server.own.auto_minimize, server.own.ticker]);
  }
});

test('the language is known before the settings are read, and a damaged file stays where it is', (t) => {
  const file = join(folder(t), 'settings.json');
  assert.equal(keptLanguage(file), undefined);
  const kept = (value) => JSON.stringify({ settings: { language: { value, own: true } } });
  const before = JSON.stringify({ settings: { theme: { value: 'dark', own: true } } });
  for (const [text, language] of [['{', undefined], ['{}', undefined], ['{"settings":{}}', undefined], [before, 'ko'], [kept('xx'), undefined], [kept('en'), 'en'], [kept('ko'), 'ko']]) {
    writeFileSync(file, text);
    assert.equal(keptLanguage(file), language);
    assert.equal(readFileSync(file, 'utf8'), text);
  }
});

test('a new app speaks English, and one from before there was a choice keeps its Korean', (t) => {
  const run = (kept, earlier, at = folder(t)) => {
    if (kept) writeFileSync(join(at, 'settings.json'), JSON.stringify({ settings: kept }));
    if (earlier) writeFileSync(join(at, 'preferences.json'), JSON.stringify(earlier));
    const { MUSELENS_LANGUAGE: _, ...env } = process.env;
    const module = new URL('../out/test/app-settings.mjs', import.meta.url).href;
    const code = `import { AppSettings, settingsBefore } from ${JSON.stringify(module)};
      const [settings, own, host] = process.argv.slice(1);
      const app = new AppSettings(settings, undefined, () => settingsBefore(own, host));
      console.log(app.values.language);`;
    const files = ['settings.json', 'own.json', 'preferences.json'].map((name) => join(at, name));
    return execFileSync(process.execPath, ['--input-type=module', '-e', code, ...files], { encoding: 'utf8', env }).trim();
  };
  assert.equal(run(), 'en');
  assert.equal(run({ theme: { value: 'dark', own: true } }), 'ko');
  assert.equal(run({ language: { value: 'en', own: false } }), 'en');
  assert.equal(run({ language: { value: 'ko', own: false } }), 'ko');
  assert.equal(run(undefined, { theme: 'dark' }), 'ko');
  // What a new app wrote at its first start does not make it an old one at the next.
  const at = folder(t);
  assert.equal(run(undefined, undefined, at), 'en');
  assert.equal(run(undefined, { extensiveTracing: false }, at), 'en');
});
