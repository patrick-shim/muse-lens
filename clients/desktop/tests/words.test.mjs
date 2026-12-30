// The words of the app: English in the code, and the Korean of each in a catalog.
import assert from 'node:assert/strict';
import { readdir, readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const at = (path) => fileURLToPath(new URL(path, import.meta.url));
const read = async (path) => JSON.parse(await readFile(at(path), 'utf8'));
const code = async () => {
  const files = (await readdir(at('../src'), { recursive: true })).filter((file) => /\.c?tsx?$/.test(file));
  return Promise.all(files.map(async (file) => ({ file, text: await readFile(at(`../src/${file}`), 'utf8') })));
};

test('the catalog of the app has what its code says, and nothing else', async () => {
  const [catalog, shared, files] = await Promise.all([read('../src/shared/words/ko.json'), read('../../../ui/src/words/ko.json'), code()]);
  const all = files.map(({ text }) => text).join('\n').replaceAll("\\'", "'");
  assert.deepEqual(Object.keys(catalog).filter((phrase) => !all.includes(phrase)), [], 'nothing says these');
  assert.deepEqual(Object.keys(catalog).filter((phrase) => Object.hasOwn(shared, phrase)), [], 'the shared components have these already');
  const names = (phrase) => [...new Set(phrase.match(/\{\w+\}/g))].sort();
  for (const [phrase, said] of Object.entries(catalog)) assert.deepEqual(names(said), names(phrase), phrase);
});

test('no words are made while the app is loaded, before it knows its language', async () => {
  const early = (await code()).flatMap(({ file, text }) =>
    text
      .split(/\n(?=\S)(?![\])}])/)
      .filter((part) => /^(?:export )?const /.test(part) && /\bsay\(/.test(part.split('=>')[0]))
      .map((part) => `${file}: ${part.split('\n')[0]}`),
  );
  assert.deepEqual(early, [], 'put these into inEachLanguage(() => …)');
});
