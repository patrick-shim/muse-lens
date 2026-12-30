// The program that writes captions, and a model for it that exists only for this run. The system
// starts the real one. Here the test does, and only while a scenario wants captions.
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { existsSync } from 'node:fs';
import { createServer } from 'node:http';
import { join } from 'node:path';
import { system } from './system.mjs';
import { sleep, until } from './waiting.mjs';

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

  /** What it is called there. */
  name = MODEL;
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
  /** The computers with a model, in the order in which the owner prefers them. */
  models = [new Model(), new Model()];
  get model() { return this.models[0]; }
  /** Photos that any of them was asked to describe. */
  get asked() { return this.models.reduce((sum, { asked }) => sum + asked, 0); }
  #app;
  #program;
  #running = false;
  #loop;
  said = '';
  /** Photos, by id, for which the owner wrote a caption or wanted another one: these have more than one. */
  byOwner = new Set();
  constructor(app) { this.#app = app; }

  /**
   * The first setup as the owner does it, and then the program as launchd keeps it: started
   * again whenever it ends.
   */
  async start() {
    if (this.#running) return;
    await Promise.all(this.models.map((model) => model.on()));
    const folder = join(this.#app.data, 'Captions');
    if (!existsSync(join(folder, 'config.json'))) {
      for (const [place, { address }] of this.models.entries())
        await this.#app.ask(['captions', 'save', String(place), '--address', address, '--model', MODEL]);
    }
    this.#running = true;
    this.#loop = this.#keep(join(folder, system.program('muselens-captions')));
  }
  async #keep(program) {
    while (this.#running) {
      await new Promise((done) => {
        const child = spawn(program, ['--follow'], { env: { ...system.least, MUSELENS_APP_DATA: this.#app.data, HOME: this.#app.data }, stdio: ['ignore', 'pipe', 'pipe'] });
        this.#program = child;
        for (const stream of [child.stdout, child.stderr]) stream.on('data', (more) => (this.said = (this.said + more).slice(-4000)));
        child.on('error', (error) => { this.said += error; done(); });
        child.on('close', done);
      });
      await sleep(1000);
    }
  }
  /** Waits until every photo of the archive has its caption, and only one. */
  async written(server) {
    // A photo that failed is tried again after seven minutes.
    await until('the captions of all photos', 900, async () => {
      const [{ n }] = await server.rows(`SELECT count(*) AS n FROM photos p WHERE p.current_caption_id IS NULL
        AND EXISTS (SELECT FROM photo_locations l WHERE l.file_id=p.id AND l.state='retained')`);
      return Number(n) === 0;
    }, 2000);
    const twice = (await server.rows('SELECT file_id FROM captions GROUP BY file_id HAVING count(*)>1')).filter(({ file_id: id }) => !this.byOwner.has(id));
    if (twice.length) throw new Error(`${twice.length} photos got more than one caption`);
  }
  /** Ends it in the middle of a photo. It is started again. */
  kill() { this.#program?.kill('SIGKILL'); }
  async stop() {
    this.#running = false;
    this.kill();
    await this.#loop;
    await Promise.all(this.models.map((model) => model.off()));
  }
}
