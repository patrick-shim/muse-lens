import assert from 'node:assert/strict';
import { test } from 'node:test';
import { browserName } from '../out/test/host/base/browser-name.mjs';

test('the browser tells Instagram its system and its Chrome, and not the app or Electron', () => {
  for (const system of ['Macintosh; Intel Mac OS X 10_15_7', 'Windows NT 10.0; Win64; x64', 'X11; Linux x86_64'])
    for (const app of ['MuseLens/0.0.26 ', 'Another app/1.2 ', '']) {
      const told = browserName(`Mozilla/5.0 (${system}) AppleWebKit/537.36 (KHTML, like Gecko) ${app}Chrome/156.0.8078.159 Electron/45.8.2 Safari/537.36`);
      assert.equal(told, `Mozilla/5.0 (${system}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/156.0.8078.159 Safari/537.36`);
      assert.equal(browserName(told), told);
    }
});
