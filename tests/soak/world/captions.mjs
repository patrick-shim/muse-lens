// The program that writes captions, and a model for it that exists only for this run. launchd
// starts the real one. Here the test does, and only while a scenario wants captions.
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync, mkdirSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { join } from 'node:path';
import { sleep } from './waiting.mjs';

const ARCHIVE = '11111111-1111-4111-8111-111111111111';
const MODEL = 'soak-vision:latest';
const digest = createHash('sha256').update(MODEL).digest('hex');
const LIGHT = ['soft morning light', 'warm evening light', 'cool even light', 'bright noon light'];
const PLACES = ['a narrow stone street', 'a quiet harbor', 'a small green garden', 'a wide wooden porch'];

/** An Ollama that sees nothing and always has something to say. */
class Model {
  /** Photos that it was asked to describe. */
  asked = 0;
  /** How many of the next answers are of no use. */
  useless = 0;
  /** Milliseconds for one answer. */
  slow = 150;
  #server;
  #port = 0;

  get address() { return `http://127.0.0.1:${this.#port}`; }
  async on() {
    this.#server = createServer((request, answer) => void this.#answer(request, answer).catch(() => request.socket.destroy()));
    await new Promise((done, failed) => this.#server.once('error', failed).listen(this.#port, '127.0.0.1', done));
    this.#port = this.#server.address().port;
  }
  /** As a computer that sleeps. */
  async off() {
    const server = this.#server;
    this.#server = undefined;
    if (!server) return;
    server.closeAllConnections();
    await new Promise((done) => server.close(done));
  }
  async #answer(request, answer) {
    let text = '';
    for await (const more of request) text += more;
    const say = (value) => answer.writeHead(200, { 'content-type': 'application/json' }).end(`${JSON.stringify(value)}\n`);
    const model = { name: MODEL, model: MODEL, digest, modified_at: '2026-01-01T00:00:00Z' };
    if (request.url === '/api/tags') return say({ models: [model] });
    if (request.url === '/api/ps') return say({ models: [{ ...model, size_vram: 1 << 30 }] });
    if (request.url === '/api/show') return say({ capabilities: ['completion', 'vision'] });
    if (request.url !== '/api/chat') return answer.writeHead(404).end();
    const { format, messages } = JSON.parse(text);
    const image = createHash('sha256').update(messages[0].images[0]).digest();
    await sleep(this.slow);
    this.asked++;
    const place = PLACES[image[0] % 4];
    const light = LIGHT[image[1] % 4];
    const sentence = `A person in a dark blue coat stands in ${place}, looking to the side in ${light}, with pale walls and a few plants in the background.`;
    const content = this.useless > 0 ? (this.useless--, 'A coat.')
      : format ? JSON.stringify({ subject: 'A person in a dark blue coat stands and looks to the side', setting: `${place} in ${light}, with pale walls and a few plants in the background` })
      : sentence;
    say({ model: MODEL, message: { role: 'assistant', content }, done: true, done_reason: 'stop', load_duration: 0, total_duration: this.slow * 1e6 });
  }
}

export class Captions {
  model = new Model();
  #app;
  #program;
  #running = false;
  #loop;
  said = '';
  constructor(app) { this.#app = app; }

  /**
   * What the first setup of the owner leaves, and then the program as launchd keeps it: started
   * again whenever it ends.
   */
  async start() {
    if (this.#running) return;
    await this.model.on();
    const folder = join(this.#app.data, 'Captions');
    if (!existsSync(join(folder, 'config.json'))) {
      await this.#app.quit();
      mkdirSync(folder, { recursive: true, mode: 0o700 });
      const slot = { archive: ARCHIVE, provider: 'ollama', origin: this.model.address, model: MODEL, digest, approved: null, keyed: false };
      writeFileSync(join(folder, 'config.json'), JSON.stringify({ slots: [slot, null, null, null], threshold: null }), { mode: 0o600 });
      // The app brings the program when it starts.
      await this.#app.start();
    }
    this.#running = true;
    this.#loop = this.#keep(join(folder, 'muselens-captions'));
  }
  async #keep(program) {
    while (this.#running) {
      await new Promise((done) => {
        const child = spawn(program, ['--follow'], { env: { MUSELENS_APP_DATA: this.#app.data, HOME: this.#app.data }, stdio: ['ignore', 'pipe', 'pipe'] });
        this.#program = child;
        for (const stream of [child.stdout, child.stderr]) stream.on('data', (more) => (this.said = (this.said + more).slice(-4000)));
        child.on('error', (error) => { this.said += error; done(); });
        child.on('close', done);
      });
      await sleep(1000);
    }
  }
  /** Ends it in the middle of a photo. It is started again. */
  kill() { this.#program?.kill('SIGKILL'); }
  async stop() {
    this.#running = false;
    this.kill();
    await this.#loop;
    await this.model.off();
  }
}
