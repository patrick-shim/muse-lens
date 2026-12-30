// What guard.mjs stops, with invented secrets, in a repository of its own and a remote beside it.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
const NOREPLY = '1+demo@users.noreply.github.com';

/** A checkout with the hooks on. `push` goes to a folder that stands for the address `url`. */
function checkout(t, { url = 'https://github.com/demo/other', list = true, mail = NOREPLY } = {}) {
  const folder = mkdtempSync(join(tmpdir(), 'guard-'));
  t.after(() => rmSync(folder, { recursive: true }));
  const at = join(folder, 'work');
  const env = { ...process.env, HOME: folder, USERPROFILE: folder, GIT_CONFIG_GLOBAL: join(folder, 'config'), CI: '' };
  for (const name of Object.keys(env)) if (/^GIT_(?!CONFIG_GLOBAL)/.test(name)) delete env[name];
  const git = (...args) => { const { status, stderr } = spawnSync('git', args, { cwd: at, env, encoding: 'utf8' }); return { status, stderr }; };
  mkdirSync(at);
  spawnSync('git', ['init', '-q', '--bare', join(folder, 'remote')], { env });
  git('init', '-q');
  for (const [name, value] of [['user.name', 'Demo'], ['user.email', mail], [`url.${join(folder, 'remote')}.insteadOf`, 'none:'], ['remote.origin.url', url], ['remote.origin.fetch', '+refs/heads/*:refs/remotes/origin/*'], ['commit.gpgsign', 'false']]) git('config', name, value);
  for (const file of ['.githooks', '.gitignore', 'release.json', 'scripts/guard.mjs', 'scripts/secrets.mjs', 'scripts/pictures.json']) cpSync(join(root, file), join(at, file), { recursive: true });
  if (list) writeFileSync(join(folder, 'words.txt'), '# People\n홍길순\nhome-server-\\d\n');
  spawnSync('node', ['scripts/guard.mjs', 'on', ...(list ? [join(folder, 'words.txt')] : [])], { cwd: at, env });
  const put = (file, text) => { mkdirSync(join(at, dirname(file)), { recursive: true }); writeFileSync(join(at, file), text); };
  const commit = (message = 'A change', ...more) => git('commit', '-qm', message, ...more);
  const push = (line) => spawnSync('sh', ['.githooks/pre-push', 'origin', url], { cwd: at, env, encoding: 'utf8', input: line ?? `refs/heads/main ${spawnSync('git', ['rev-parse', 'HEAD'], { cwd: at, env, encoding: 'utf8' }).stdout.trim()} refs/heads/main ${'0'.repeat(40)}\n` });
  git('add', '-A');
  const start = commit('Start');
  assert.equal(start.status, 0, start.stderr);
  return { at, git, put, commit, push };
}

const KEY = `-----BEGIN PRIVATE ${'KEY'}-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\n`;
const TOKEN = `ghp_${'a1B2'.repeat(9)}`;

test('a commit with something private is stopped, and what is stopped is not repeated', (t) => {
  const { git, put, commit } = checkout(t);
  const cases = {
    'settings/operator.env': 'PASSWORD=1\n',
    'server/private.pem': 'x',
    'copy.dump': 'x',
    'Default/Cookies': 'x',
    'a.rs': `let a = "${KEY}";`,
    'b.ts': `const a = '${TOKEN}';`,
    'c.json': `{"db":"postgresql://app:${'Zk3'.repeat(5)}@db.home/x"}`,
    'd.md': `It runs on ${'192.168'}.37.4.\n`,
    'e.sh': `cd /${'Users'}/chulsoo/photos\n`,
    'f.md': '홍길순 asked for it\n',
    'g.md': 'See HOME-SERVER-7\n',
    'h.txt': Buffer.from('SQLite format 3\0abc'),
    'i.bin': Buffer.from([0xff, 0xd8, 0xff, 0xe0, 1, 2]),
    'j.md': `https://claude.${'ai'}/code/session_01ABCDEFGHJK\n`,
    'k.txt': `sessionid=${'12345678'}%3AabcDEF`,
  };
  for (const [file, text] of Object.entries(cases)) {
    put(file, text);
    assert.equal(git('add', '-f', file).status, 0);
    const { status, stderr } = commit();
    assert.equal(status, 1, `${file} got in`);
    assert.match(stderr, new RegExp(`^${file.replace(/[.]/g, '\\.')}`, 'm'));
    assert.doesNotMatch(stderr, /MIIEv|ghp_|Zk3|37\.4|chulsoo|홍길순|12345678/);
    git('rm', '-q', '--cached', file);
  }
  put('good.md', 'It runs on 192.168.0.20, in /Users/demo.\n');
  git('add', 'good.md');
  assert.equal(commit().status, 0);
});

test('git leaves out by itself what the kinds of the guard are', (t) => {
  const { git } = checkout(t);
  for (const file of ['.env', 'a/server.env', 'a/x.pem', 'a/x.crt', 'a/schema_dsn', 'a/x.dump', 'a/x.sqlite3', 'a/x.log', 'b/Cookies', 'b/Local Storage/x', 'x.zip', 'secrets/a', 'backups/a', 'bootstrap.toml', 'a/recovery-keys.json', 'a/server_key', 'x.har'])
    assert.equal(git('check-ignore', '-q', file).status, 0, file);
  assert.equal(git('check-ignore', '-q', '.env.example').status, 1);
});

test('a push is stopped for what a later commit took out, and for a commit that went around the hook', (t) => {
  const { git, put, commit, push } = checkout(t);
  assert.equal(push().status, 0);
  put('a.txt', TOKEN);
  git('add', '-A');
  assert.equal(commit('In', '--no-verify').status, 0);
  put('a.txt', 'nothing');
  git('add', '-A');
  assert.equal(commit('Out').status, 0);
  const { status, stderr } = push();
  assert.equal(status, 1);
  assert.match(stderr, /^a\.txt:1 holds a key/m);
});

test('to the public repository goes no name, no conversation and no mail address, and nothing without the list', (t) => {
  const url = `git@github.com:${JSON.parse(readFileSync(join(root, 'release.json'), 'utf8')).repository}.git`;
  const open = checkout(t, { url });
  assert.equal(open.push().status, 0);
  for (const message of [`A change\n\nhttps://claude.${'ai'}/code/session_01ABCDEFGHJK`, 'For 홍길순', 'A change\n\nRequested by **Demo**']) {
    open.put('a.md', message.slice(0, 3));
    open.git('add', '-A');
    assert.equal(open.commit(message).status, 1, message);
    assert.equal(open.commit(message, '--no-verify').status, 0);
    assert.equal(open.push().status, 1, message);
    open.git('reset', '-q', '--hard', 'HEAD~1');
  }
  assert.match(checkout(t, { url, mail: 'demo@photos.example.com' }).push().stderr, /mail address of its author/);
  assert.match(checkout(t, { url, list: false }).push().stderr, /list of private words is missing/);
  const other = checkout(t);
  other.put('a.md', 'a');
  other.git('add', '-A');
  assert.equal(other.commit(`A change\n\nhttps://claude.${'ai'}/code/session_01ABCDEFGHJK`).status, 0);
  assert.equal(other.push().status, 0);
});

test('a word that programs of others have too is stopped in the repository, and there only as the list says', (t) => {
  const { at, git, put, commit } = checkout(t);
  writeFileSync(join(at, '../words.txt'), '홍길순\n\\bglue\\b\n# in programs: /glue/\n');
  put('a.md', 'glue');
  git('add', 'a.md');
  assert.equal(commit().status, 1);
  const look = (text, file = 'app/program') => { put(file, text); return spawnSync('node', ['scripts/guard.mjs', 'folder', 'app'], { cwd: at, encoding: 'utf8' }).status; };
  assert.deepEqual(['\0a glue b', '/opt/glue/x', '홍길순', 'x'].map((text) => look(text)), [0, 1, 1, 0]);
  // The libraries and keyrings of a system are no secret, and one beside them is.
  assert.deepEqual([['usr/lib/a/libtls.so.30', KEY], ['etc/apt/trusted.gpg.d/ubuntu.gpg', 'x'], ['usr/lib/a/libtls.so.31', TOKEN]].map(([file, text]) => look(text, `app/${file}`)), [0, 0, 1]);
});
