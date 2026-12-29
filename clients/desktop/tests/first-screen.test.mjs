import { test } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';
import { FIRST_STEPS } from './fixtures/first-screen.mjs';

test('the first screen has the mark that the checks of the real app wait for', async () => {
  const { outputFiles } = await build({
    stdin: {
      contents: `import { renderToStaticMarkup } from 'react-dom/server';
        import { FirstSteps } from './src/renderer/connecting/FirstSteps';
        const engine = { connection: 'needs_code', joining: { busy: false } };
        export const page = renderToStaticMarkup(<FirstSteps view={{ engine, signedIn: false }} go={() => {}} />);`,
      loader: 'tsx',
      resolveDir: fileURLToPath(new URL('..', import.meta.url)),
    },
    bundle: true, write: false, platform: 'node', format: 'cjs', jsx: 'automatic', logLevel: 'silent',
    loader: { '.woff2': 'empty', '.css': 'empty' },
    alias: Object.fromEntries(['react', 'react-dom'].map((name) => [name, fileURLToPath(new URL(`../node_modules/${name}`, import.meta.url))])),
  });
  const module = { exports: {} };
  new Function('module', 'exports', 'require', outputFiles[0].text)(module, module.exports, process.getBuiltinModule('module').createRequire(import.meta.url));
  assert.match(module.exports.page, new RegExp(`class="${FIRST_STEPS.slice(1)}"`));
});
