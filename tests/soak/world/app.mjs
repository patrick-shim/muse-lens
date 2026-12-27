// The real app with the engine of this test, used only through `muselens app`.
import { execFile, spawn } from 'node:child_process';
import { chmodSync, copyFileSync, mkdirSync, readFileSync, symlinkSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { sleep, until } from './waiting.mjs';

const clients = fileURLToPath(new URL('../../../clients/', import.meta.url));
const electron = createRequire(join(clients, 'desktop/')).call(null, 'electron');

export class App {
  #env;
  #engine;
  #muselens;
  #sitePort;
  constructor({ around, data, engine, muselens, authority, sitePort }) {
    this.data = data;
    this.#muselens = muselens;
    this.#sitePort = sitePort;
    // As in the installed app, because the program that writes captions looks for them there.
    const helpers = join(around, 'Contents', 'Helpers');
    const resources = join(around, 'Contents', 'Resources');
    for (const folder of [helpers, resources]) mkdirSync(folder, { recursive: true });
    symlinkSync(join(clients, 'mac', 'Resources'), join(resources, 'processing'));
    this.#engine = join(helpers, 'muselens-engine');
    copyFileSync(engine, this.#engine);
    copyFileSync(join(dirname(engine), 'muselens-captions'), join(helpers, 'muselens-captions'));
    // The app starts it without the PATH of this shell.
    const processor = readFileSync(new URL('../helpers/muselens-processor', import.meta.url), 'utf8');
    writeFileSync(join(helpers, 'muselens-processor'), processor.replace(/^#!.*/, `#!${process.execPath}`));
    for (const name of ['muselens-engine', 'muselens-captions', 'muselens-processor']) chmodSync(join(helpers, name), 0o700);
    this.#env = {
      ...process.env, MUSELENS_APP_DATA: data, MUSELENS_DATA: data, MUSELENS_HELPERS: helpers,
      MUSELENS_RESOURCES: join(clients, 'mac', 'Resources'), SSL_CERT_FILE: authority,
    };
    for (const name of ['HTTP_PROXY', 'HTTPS_PROXY', 'http_proxy', 'https_proxy', 'ALL_PROXY', 'all_proxy']) delete this.#env[name];
  }

  /** How a command ended and what it said: { code, answers }. */
  run(words, { input = '', seconds = 300 } = {}) {
    return new Promise((done, failed) => {
      const child = spawn(this.#muselens, ['app', '--json', ...words], { env: this.#env, stdio: ['pipe', 'pipe', 'pipe'], timeout: seconds * 1000 });
      let said = '';
      child.stdout.on('data', (more) => (said += more));
      child.stderr.on('data', (more) => (said += more));
      child.on('error', failed);
      child.on('close', (code) => done({ code, answers: said.split('\n').filter(Boolean).map((line) => { try { return JSON.parse(line); } catch { return { line }; } }) }));
      child.stdin.on('error', () => {}).end(input);
    });
  }
  /** Runs a command that has to succeed, and gives its last answer. */
  async ask(words, options) {
    const { code, answers } = await this.run(words, options);
    if (code !== 0) throw new Error(`muselens app ${words.join(' ')} ended with ${code}: ${JSON.stringify(answers.at(-1))}`);
    return answers.at(-1);
  }
  status() { return this.ask(['status']); }
  start() {
    // Chromium finds every address on this computer, so nothing of the test can leave it.
    return this.ask([
      'start', '--program', electron, '--', ...(process.platform === 'linux' ? ['--no-sandbox'] : []),
      '--no-proxy-server', '--ignore-certificate-errors',
      `--host-resolver-rules=MAP *:443 127.0.0.1:${this.#sitePort}, MAP * 127.0.0.1`, join(clients, 'desktop'),
    ]);
  }
  /** Starts collecting and gives back control once `posts` of it are done. */
  async collectUntil(account, posts) {
    await this.ask(['collect', account]);
    await this.reached((run) => run.state === 'working' && run.postsDone >= posts, `${posts} finished posts`);
  }
  /** Waits for a state of the work. A rest that the app told of, to protect the account, is not counted. */
  async reached(wanted, what, seconds = 300) {
    let left = seconds * 1000;
    for (let last = Date.now(); left > 0; await sleep(300)) {
      const { run } = await this.status();
      if (wanted(run)) return;
      const now = Date.now();
      if (!(run.state === 'working' && run.pause?.until > now)) left -= now - last;
      last = now;
    }
    throw new Error(`${what} did not come within ${seconds} seconds`);
  }
  /** The run stands still, and the owner is told exactly why. */
  told(situation) {
    return this.reached((run) => run.situation === situation, `the word that this is ${situation}`, 60);
  }
  /** Goes on with `words` until the collection is done. */
  finish(...words) { return this.ask([...words, '--wait', '--timeout', '1500'], { seconds: 1560 }); }
  /**
   * After a disturbance: the app goes on by itself, or stands still and says why. Then the owner
   * asks once more, as they would. It gives back what the owner had to be told, if anything.
   */
  async settle(account) {
    const { code, answers } = await this.run(['wait', '--timeout', '600'], { seconds: 660 });
    if (code === 0) return undefined;
    await this.finish('collect', account);
    return answers.at(-1);
  }
  quit() { return this.ask(['quit']); }
  /** Ends the app and all it started in the middle of everything, as a power cut does. */
  async kill() {
    const { pid } = JSON.parse(readFileSync(join(this.data, 'Operations', 'Control', 'control.json'), 'utf8'));
    process.kill(-pid, 'SIGKILL');
    await until('the end of the app', 20, () => { try { process.kill(pid, 0); return false; } catch { return true; } }, 100);
    await sleep(300);
  }
  /** Ends only the engine, as a crash of it does. The app stays. */
  async killEngine() {
    const { stdout } = await promisify(execFile)('ps', ['-axo', 'pid=,command=']);
    const engines = stdout.split('\n').filter((line) => line.includes(this.#engine)).map((line) => parseInt(line, 10));
    if (!engines.length) throw new Error('no engine runs');
    for (const pid of engines) process.kill(pid, 'SIGKILL');
  }
  async logs(last = 40) { return (await this.run(['logs', '--last', String(last)])).answers; }
}
