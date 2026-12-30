// The real app with the engine of this test, used only through `muselens app`.
import { spawn, spawnSync } from 'node:child_process';
import { chmodSync, copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, symlinkSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { electron, quiet } from '../../../clients/desktop/tests/fixtures/electron.mjs';
import { inside } from './inside.mjs';
import { system } from './system.mjs';
import { sleep, until } from './waiting.mjs';

/** The app of this version. */
export const CLIENTS = fileURLToPath(new URL('../../../clients/', import.meta.url));

/**
 * Any other engine would ask the real Instagram for the photos that a test made up. Every test
 * with a made-up Instagram has its app from here, so none starts without this answer.
 */
export function getsPhotosOnlyFrom(engine, port) {
  const { stdout, error } = spawnSync(engine, ['--soak-site'], { encoding: 'utf8', timeout: 20_000, stdio: ['ignore', 'pipe', 'ignore'], windowsHide: true });
  if (error?.code === 'ENOENT') throw new Error(`there is no engine at ${engine}`);
  const site = stdout?.trim();
  if (site === String(port)) return;
  throw new Error(`${engine} ${/^\d+$/.test(site) ? `gets its photos from port ${site} and not from ${port}: build it with the same MUSELENS_SOAK_SITE_PORT`
    : 'does not say that it is one for these tests, and could ask the real Instagram: build it with --features soak'}. Nothing was started.`);
}

export class App {
  #around;
  #clients;
  #env;
  #engine;
  #muselens;
  /** The seconds that a collection may take when nothing disturbs it. */
  #patience;
  #sitePort;
  #trusted;
  /** Why an owner had to press something so that the work went on, each time. */
  hands = [];
  constructor({ around, data, clients, engine, muselens, authority, trusted, sitePort, patience }) {
    this.#patience = patience;
    this.#around = around;
    this.data = data;
    this.#sitePort = sitePort;
    this.#trusted = trusted;
    this.#env = { ...process.env, MUSELENS_APP_DATA: data, MUSELENS_DATA: data, SSL_CERT_FILE: authority };
    for (const name of ['HTTP_PROXY', 'HTTPS_PROXY', 'http_proxy', 'https_proxy', 'ALL_PROXY', 'all_proxy']) delete this.#env[name];
    this.#install({ clients, engine, muselens });
  }
  /** Puts a version in the place of the one that is there, if any. */
  #install({ clients, engine, muselens }) {
    getsPhotosOnlyFrom(engine, this.#sitePort);
    this.#clients = clients;
    this.#muselens = muselens;
    // As in the installed app, because the program that writes captions looks for them there.
    const helpers = join(this.#around, 'Contents', 'Helpers');
    const models = join(this.#around, 'Contents', system.processing);
    for (const folder of [helpers, dirname(models)]) mkdirSync(folder, { recursive: true });
    // An app from before 0.00.16 has them once for each system.
    const processing = ['shared', system.formerClients].map((half) => join(clients, half, 'Resources')).find(existsSync);
    rmSync(models, { force: true, recursive: true });
    symlinkSync(processing, models, 'junction');
    const bring = (from, name) => {
      const to = join(helpers, system.program(name));
      // A program that still runs keeps its own file.
      rmSync(to, { force: true });
      copyFileSync(from, to);
      chmodSync(to, 0o700);
      return to;
    };
    const built = (name) => join(dirname(engine), system.program(name));
    this.#engine = bring(engine, 'muselens-engine');
    bring(built('muselens-captions'), 'muselens-captions');
    bring(built('soak-processor'), 'muselens-processor');
    bring(muselens, 'muselens');
    Object.assign(this.#env, { MUSELENS_HELPERS: helpers, MUSELENS_RESOURCES: processing });
  }
  /** Another version takes its place, as the updater does it: the app ends, its files change, it begins again. */
  async update(version, how) {
    await this.quit();
    await until('the end of the app', 60, () => !existsSync(this.#control) || !this.#runs(), 200);
    this.#install(version);
    await this.start({ ...how, updated: true });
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
  /** With `open`, `inside()` can look into it. `updated`: as the updater starts a new version. */
  start({ open = false, updated = false } = {}) {
    const { main, pages } = this.looks;
    // Chromium finds every address on this computer, so nothing of the test can leave it.
    return this.ask([
      'start', '--program', electron, '--', ...quiet, ...system.browser,
      ...(open ? [`--inspect=127.0.0.1:${main}`, `--remote-debugging-port=${pages}`] : []),
      '--no-proxy-server', this.#trusted,
      `--host-resolver-rules=MAP *:443 127.0.0.1:${this.#sitePort}, MAP * 127.0.0.1`, join(this.#clients, 'desktop'),
      ...(updated ? ['--updated', '--hidden'] : []),
    ]);
  }
  /** With a new code of the server, as for a new computer. */
  async connect(server, label = 'Soak') {
    const { code } = await server.ask('computers', 'code', '--label', label);
    await this.ask(['connect', '--code-file', '-', '--name', label], { input: code });
  }
  /** Until it shows this number and waits to be accepted, or waits no longer. */
  asks(digits) {
    return until(`the number ${digits}`, 60, async () => (await this.status()).engine.joining.digits === digits);
  }
  /** Starts collecting and gives back control once `posts` more of it are done. Those of earlier runs count as done from the start. */
  async collectUntil(account, posts) {
    await this.ask(['collect', account]);
    let before;
    await this.reached((run) => {
      if (run.state !== 'working' || run.postsTotal === undefined) return false;
      before ??= run.postsDone;
      return run.postsDone >= before + posts;
    }, `${posts} finished posts`);
  }
  /** Waits for a state of the work. A rest that the app told of, to protect the account, is not counted. */
  async reached(wanted, what, seconds = 300) {
    let left = seconds * 1000;
    const trail = [];
    for (let last = Date.now(); left > 0; await sleep(300)) {
      const { run } = await this.status();
      if (wanted(run)) return;
      const seen = [run.state, run.situation, run.step, `${run.postsDone}/${run.postsTotal ?? '?'}`].filter(Boolean).join(' ');
      if (trail.at(-1) !== seen) trail.push(seen);
      const now = Date.now();
      if (!(run.state === 'working' && run.pause?.until > now)) left -= now - last;
      last = now;
    }
    throw new Error(`${what} did not come within ${seconds} seconds. The app said: ${trail.slice(-30).join(', ')}`);
  }
  /** The run stands still, and the owner is told exactly why. */
  told(situation, seconds = 60) {
    return this.reached((run) => run.situation === situation, `the word that this is ${situation}`, seconds);
  }
  /** The owner sees this problem of the server. The app asks for them once a minute. */
  seesProblem(kind) {
    return until(`the word of ${kind}`, 240, async () => (await this.ask(['health'])).problems?.some((one) => one.kind === kind), 2_000);
  }
  /** Goes on with `words` until the collection is done. */
  async finish(...words) {
    const { code, answers } = await this.#end([...words, '--wait']);
    if (code !== 0) throw new Error(`muselens app ${words.join(' ')} ended with ${code}: ${JSON.stringify(answers.at(-1))}`);
  }
  /** Waits for the end that `words` wait for. A rest to protect the account may come at any time and takes as long as it says. */
  async #end(words) {
    const once = this.#patience ?? 600;
    const first = await this.run([...words, '--timeout', String(once)], { seconds: once + 60 });
    if (first.answers.at(-1)?.error?.code !== 'still_working') return first;
    await this.reached(({ state }) => !['working', 'waiting'].includes(state), 'the end of the collection', this.#patience ?? 900);
    return this.run(['wait', '--timeout', '60']);
  }
  /**
   * After a disturbance: the app goes on by itself, or stands still and says why. Then the owner
   * asks once more, as they would. It gives back what the owner had to be told, if anything.
   */
  async settle(account) {
    const why = await this.stands();
    if (!why) return undefined;
    this.hands.push(why.error?.code ?? 'unknown');
    await this.finish('collect', account);
    return why;
  }
  /** Waits for the end of the work, and gives back what the app said if it stands still instead. */
  async stands() {
    const { code, answers } = await this.#end(['wait']);
    return code === 0 ? undefined : answers.at(-1) ?? {};
  }
  quit() { return this.ask(['quit']); }
  get #control() { return join(this.data, 'Operations', 'Control', 'control.json'); }
  #pid() { return JSON.parse(readFileSync(this.#control, 'utf8')).pid; }
  #runs() { try { return process.kill(this.#pid(), 0); } catch { return false; } }
  /** Where an app that was started with `open` can be looked into. */
  get looks() { return { main: this.#sitePort + 1, pages: this.#sitePort + 2 }; }
  inside() { return inside(this.looks, this.#pid()); }
  /** The open files of the app and all it started, where the system tells. */
  files() { return system.files(this.#pid()); }
  memory() { return system.memory(this.#pid()); }
  /** Ends the app and all it started in the middle of everything, as a power cut does. */
  async kill() {
    const pid = this.#pid();
    await system.killTree(pid);
    await until('the end of the app', 20, () => { try { process.kill(pid, 0); return false; } catch { return true; } }, 100);
    await sleep(300);
  }
  /** Ends only the engine, as a crash of it does. The app stays. */
  async killEngine() {
    if (!(await system.killProgram(this.#engine))) throw new Error('no engine runs');
  }
  /** The engine still runs, but it hangs. */
  async freezeEngine() {
    if (!(await system.freezeProgram(this.#engine))) throw new Error('no engine runs');
  }
  /** Ends all that is drawn, the page of Instagram and the screen of the app, as for a lack of memory. */
  async killPages() {
    if (!(await system.killProgram(...this.#pages))) throw new Error('no page is drawn');
  }
  /** The pages stay, but answer nothing any more. */
  async freezePages() {
    if (!(await system.freezeProgram(...this.#pages))) throw new Error('no page is drawn');
  }
  get #pages() { return ['--type=renderer', `--user-data-dir=${this.data}`]; }
  async logs(last = 40) { return (await this.run(['logs', '--last', String(last)])).answers; }
}
