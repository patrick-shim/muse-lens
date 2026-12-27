import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { hasLockedLogin, takeLoginAlong } from '../out/test/login-copy.mjs';

/** Turns the bytes around, as a stand-in for the key. */
const lock = (bytes) => Buffer.from(bytes).reverse();
const unlock = (bytes) => lock(bytes).toString('utf8');

function partition(t, version = 24) {
  const folder = mkdtempSync(join(tmpdir(), 'scrapper-login-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  mkdirSync(join(folder, 'p'));
  const db = new DatabaseSync(join(folder, 'p', 'Cookies'));
  db.exec(`CREATE TABLE meta(key TEXT, value TEXT); INSERT INTO meta VALUES('version','${version}');
    CREATE TABLE cookies(host_key TEXT,top_frame_site_key TEXT,name TEXT,value TEXT,encrypted_value BLOB,path TEXT,
      expires_utc INTEGER,is_secure INTEGER,is_httponly INTEGER,has_expires INTEGER,samesite INTEGER)`);
  const add = (host, name, value, bound = host) =>
    db.prepare(`INSERT INTO cookies VALUES(?,'',?,'',?,'/',13443235200000000,1,1,1,0)`)
      .run(host, name, lock(Buffer.concat([version >= 24 ? createHash('sha256').update(bound).digest() : Buffer.alloc(0), Buffer.from(value)])));
  return { path: join(folder, 'p'), add, db };
}
const never = () => assert.fail('not refused');
const all = (path) => {
  const db = new DatabaseSync(join(path, 'Cookies'));
  try {
    return db.prepare('SELECT name,value,length(encrypted_value) AS locked FROM cookies ORDER BY rowid').all().map((c) => ({ ...c }));
  } finally {
    db.close();
  }
};
const files = (path) => readdirSync(path).sort();

test('the login of an earlier version is taken along, for any host', async (t) => {
  for (const version of [20, 24]) {
    const p = partition(t, version);
    // Many hosts, as the bytes in front are damaged in many ways.
    for (let i = 0; i < 200; i++) p.add(`.h${i}.instagram.com`, 'sessionid', `7%3Aabc${i}`);
    p.db.exec(`INSERT INTO cookies VALUES('x','','plain','seen',x'','/',0,0,0,0,-1)`);
    p.db.close();
    assert.ok(hasLockedLogin(p.path));
    assert.ok(await takeLoginAlong(p.path, unlock, never));
    assert.deepEqual(all(p.path), [
      ...Array.from({ length: 200 }, (_, i) => ({ name: 'sessionid', value: `7%3Aabc${i}`, locked: 0 })),
      { name: 'plain', value: 'seen', locked: 0 },
    ]);
    // What was there stays as a copy, and nobody is asked again.
    assert.deepEqual(files(p.path), ['Cookies', 'Cookies.earlier']);
    assert.equal(hasLockedLogin(p.path), false);
    assert.ok(await takeLoginAlong(p.path, never, never));
  }
});

test('without a key the login waits, or is put aside when the owner wants that', async (t) => {
  const p = partition(t);
  p.add('.instagram.com', 'sessionid', 'x');
  p.db.close();
  const refuse = () => { throw new Error('refused'); };
  assert.equal(await takeLoginAlong(p.path, refuse, () => false), false);
  assert.equal(all(p.path)[0].locked > 0, true);
  assert.deepEqual(files(p.path), ['Cookies']);
  assert.equal(await takeLoginAlong(p.path, refuse, () => true), true);
  assert.deepEqual(files(p.path), ['Cookies.earlier']);
  assert.equal(hasLockedLogin(p.path), false);
});

test('without a file, or with one that is no file of cookies, the app still opens', async (t) => {
  const p = partition(t);
  p.db.close();
  rmSync(join(p.path, 'Cookies'));
  assert.equal(hasLockedLogin(p.path), false);
  assert.ok(await takeLoginAlong(p.path, never, never));
  writeFileSync(join(p.path, 'Cookies'), 'something else entirely');
  assert.equal(hasLockedLogin(p.path), false);
  assert.ok(await takeLoginAlong(p.path, never, never));
  assert.ok(existsSync(join(p.path, 'Cookies')));
});

test('one damaged cookie does not cost the others', async (t) => {
  const p = partition(t);
  p.add('.instagram.com', 'good', 'x');
  p.add('.instagram.com', 'bad', 'y');
  p.add('.instagram.com', 'moved', 'w', '.elsewhere.com');
  p.add('.instagram.com', 'last', 'z');
  p.db.close();
  let calls = 0;
  assert.ok(await takeLoginAlong(p.path, (bytes) => { if (++calls === 2) throw new Error('damaged'); return unlock(bytes); }, never));
  assert.deepEqual(all(p.path).map((c) => c.name), ['good', 'last']);
});

test('a move that was cut off goes on', async (t) => {
  const from = async (change) => {
    const p = partition(t);
    p.add('.instagram.com', 'sessionid', 'x');
    p.db.close();
    // As the first 0.00.12 left it: a copy beside the file that Chromium was to fill.
    writeFileSync(join(p.path, 'Cookies.locked'), readFileSync(join(p.path, 'Cookies')));
    const db = new DatabaseSync(join(p.path, 'Cookies'));
    db.exec(change);
    db.close();
    assert.ok(hasLockedLogin(p.path));
    assert.ok(await takeLoginAlong(p.path, unlock, never));
    assert.deepEqual(files(p.path), ['Cookies', 'Cookies.earlier']);
    return all(p.path);
  };
  const taken = [{ name: 'sessionid', value: 'x', locked: 0 }];
  assert.deepEqual(await from(''), taken);
  // Chromium dropped the locked ones.
  assert.deepEqual(await from('DELETE FROM cookies'), taken);
  // A newer login stays.
  assert.deepEqual(await from(`UPDATE cookies SET value='newer',encrypted_value=x''`), [{ name: 'sessionid', value: 'newer', locked: 0 }]);
});
