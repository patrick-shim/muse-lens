// scripts/update-key.sh finds the publishing key under its name of today and the one before MuseLens.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { chmodSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { test } from 'node:test';

const script = fileURLToPath(new URL('../../../scripts/update-key.sh', import.meta.url));

/** Runs the script with a keychain that is a folder: a file for each item, empty for a locked one. */
function run(command, items) {
  const work = mkdtempSync(join(tmpdir(), 'muselens-key-'));
  try {
    const keychain = join(work, 'keychain');
    const program = (path, text) => { writeFileSync(path, `#!/bin/bash\n${text}\n`); chmodSync(path, 0o700); };
    mkdirSync(keychain);
    mkdirSync(join(work, 'release'));
    for (const [name, key] of Object.entries(items)) writeFileSync(join(keychain, name), key);
    program(join(work, 'uname'), 'echo Darwin');
    program(join(work, 'cargo'), 'exit 0');
    program(join(work, 'security'), `[[ $1 == find-generic-password ]] || { touch "${work}/written"; exit 1; }
[[ -e "${keychain}/$3" ]] || exit 44
[[ \${4:-} != -w ]] || { [[ -s "${keychain}/$3" ]] && cat "${keychain}/$3"; }`);
    program(join(work, 'release/muselens-release'), `[[ $1 != new-key ]] || touch "${work}/written"
echo "public half of $MUSELENS_UPDATE_KEY"`);
    const { status, stdout, stderr } = spawnSync('bash', [script, command], {
      encoding: 'utf8', env: { ...process.env, PATH: `${work}:${process.env.PATH}`, CARGO_TARGET_DIR: work },
    });
    return { status, stdout, stderr, written: existsSync(join(work, 'written')) };
  } finally { rmSync(work, { recursive: true, force: true }); }
}

const skip = process.platform === 'win32';
const [now, before] = ['muselens-update-key', 'scrapper-update-key'];

test('the key is found under either name', { skip }, () => {
  for (const items of [{ [now]: 'one' }, { [before]: 'one' }, { [now]: 'one', [before]: 'one' }]) {
    const { status, stdout } = run('public', items);
    assert.deepEqual([status, stdout], [0, 'public half of one\n'], JSON.stringify(items));
  }
});

test('no key, a locked one and two different ones are refused, and no key is shown', { skip }, () => {
  for (const [items, why] of [[{}, /holds no key/], [{ [before]: '' }, /locked/], [{ [now]: '', [before]: 'one' }, /locked/],
    [{ [now]: 'one', [before]: 'two' }, /different keys/]]) {
    const { status, stdout, stderr } = run('public', items);
    assert.equal(status, 1, JSON.stringify(items));
    assert.equal(stdout, '');
    assert.match(stderr, why);
    assert.doesNotMatch(stderr, /\b(one|two)\b(?! the programs)/);
  }
});

test('no second key is made beside one of either name', { skip }, () => {
  for (const name of [now, before]) {
    const { status, stderr, written } = run('new', { [name]: 'one' });
    assert.deepEqual([status, written], [1, false]);
    assert.match(stderr, /already holds a key/);
  }
});
