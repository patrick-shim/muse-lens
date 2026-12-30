// Starts the built app as a user would and reads its screen over the debugging port. For
// Windows, where Playwright's Electron launcher does not come up on the CI runner. It talks to
// the app's own window only: attaching to every target would also wait for the Instagram view.
// `node tests/smoke.mjs`, after a build for this system.
import '../../../ui/tests/korean.mjs';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { dataFolder } from './fixtures/data-folder.mjs';
import { electron, quiet } from './fixtures/electron.mjs';
import { FIRST_STEPS } from './fixtures/first-screen.mjs';

const root = fileURLToPath(new URL('..', import.meta.url));
const { around, data, remove } = await dataFolder();
const step = (name) => console.log(`smoke: ${name}`);
const within = (ms, promise) =>
  Promise.race([promise, new Promise((done) => setTimeout(done, ms).unref())]);
const port = 9333;
const child = spawn(
  electron,
  [...quiet, root, '--hidden', `--remote-debugging-port=${port}`, ...(process.platform === 'linux' ? ['--no-sandbox'] : [])],
  {
    stdio: ['ignore', 'inherit', 'inherit'],
    env: {
      ...process.env,
      MUSELENS_DATA: data,
      MUSELENS_HELPERS: process.env.MUSELENS_HELPERS ?? join(around, 'no-helpers'),
      MUSELENS_RESOURCES: join(root, '..', 'shared', 'Resources'),
    },
  },
);
let socket;
let next = 0;
const pending = new Map();
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/** Repeats `probe` until it returns something, or fails after a minute. */
async function until(what, probe) {
  for (let i = 0; i < 120; i++) {
    assert.equal(child.exitCode, null, 'the app ended by itself');
    const found = await within(2000, probe().catch(() => undefined));
    if (found) return found;
    await sleep(500);
  }
  throw new Error(`Not reached: ${what}`);
}
async function evaluate(expression) {
  const id = ++next;
  const reply = new Promise((done) => pending.set(id, done));
  socket.send(JSON.stringify({ id, method: 'Runtime.evaluate', params: { expression, returnByValue: true } }));
  return (await reply).result?.result?.value;
}
try {
  const target = await until('the window of the app', async () => {
    const list = await (await fetch(`http://127.0.0.1:${port}/json/list`)).json();
    return list.find((item) => item.type === 'page' && item.url.startsWith('app://'));
  });
  step('window');
  socket = new WebSocket(target.webSocketDebuggerUrl);
  socket.addEventListener('message', ({ data: text }) => {
    const message = JSON.parse(text);
    pending.get(message.id)?.(message);
    pending.delete(message.id);
  });
  await until('the debugging connection', async () => socket.readyState === WebSocket.OPEN);
  const shows = (text) => evaluate(`document.body.innerText.includes(${JSON.stringify(text)})`);
  await until('the first screen', () => evaluate(`!!document.querySelector(${JSON.stringify(FIRST_STEPS)})`));
  step('first screen');
  await until('the settings button', () =>
    evaluate(`(() => {
      const button = [...document.querySelectorAll('button')].find((b) => b.textContent.trim() === '설정');
      button?.click();
      return Boolean(button);
    })()`),
  );
  await until('the settings screen', () =>
    evaluate(`[...document.querySelectorAll('h1')].some((h) => h.textContent.trim() === '설정')`),
  );
  console.log('smoke: ok');
} finally {
  step('closing');
  socket?.close();
  const exited = new Promise((done) => (child.exitCode === null ? child.once('exit', done) : done()));
  child.kill();
  await within(10000, exited);
  if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
  await remove();
}
// A helper process of the app can keep the runner's pipes open.
process.exit(0);
