// The road between one computer and the server, where single requests can be lost or refused.
import { createServer, request } from 'node:http';
import { until } from './waiting.mjs';

/** The steps of a photo before its first byte is on the server. */
export const STEPS = {
  'its look': /\/analysis$/,
  'its announcement': /\/uploads\/init$/,
  'its bytes': /\/uploads\/[^/]+\/content$/,
};

export class Road {
  #server;
  #wanted;
  #refusing;
  #awaited;
  static async open({ port, to }) {
    const road = new Road();
    road.address = `http://127.0.0.1:${port}`;
    road.#server = createServer((asked, answer) => road.#pass(asked, answer, to));
    await new Promise((done, failed) => road.#server.once('error', failed).listen(port, '127.0.0.1', done));
    return road;
  }
  /**
   * The next request to such a path stays on the way: on the way there, or with `answer` on the way
   * back. `after` as many went through. Gives back `met`, which is done when it is there, and `lose`, which ends its connection.
   */
  hold(path, { answer = false, after = 0 } = {}) {
    let there;
    const met = new Promise((done) => (there = done));
    const wanted = { path, answer, after, there, sockets: [] };
    this.#wanted = wanted;
    return { met, lose: () => { this.#wanted = undefined; for (const socket of wanted.sockets) socket.destroy(); } };
  }
  /** Done when the server said yes to a request to such a path, and the app has the answer. */
  granted(path) {
    return new Promise((done) => (this.#awaited = { path, done }));
  }
  /** The next `times` requests to such a path never reach the server, and get `refusal` as it says it. */
  refuse(path, refusal, times = 1) {
    this.#refusing = { path, refusal, left: times, met: 0 };
    return this.#refusing;
  }
  letThrough() { this.#refusing = undefined; }
  #refuses(asked, answer) {
    const now = this.#refusing;
    if (!now?.left || asked.method === 'GET' || !now.path.test(asked.url)) return false;
    now.left--;
    now.met++;
    const { status, code, reason, does } = now.refusal;
    asked.resume().on('end', () => {
      answer.writeHead(status, { 'content-type': 'application/json', 'x-muselens-reason': reason, 'x-muselens-answer': does });
      answer.end(JSON.stringify({ code, message: 'Refused on the road.' }));
    });
    return true;
  }
  #pass(asked, answer, to) {
    if (this.#refuses(asked, answer)) return;
    const wanted = this.#wanted;
    const held = wanted && !wanted.sockets.length && asked.method !== 'GET' && wanted.path.test(asked.url) && wanted.after-- <= 0 && wanted;
    if (held) held.sockets.push(asked.socket);
    if (held && !held.answer) return held.there();
    const onward = request({ host: '127.0.0.1', port: to, method: asked.method, path: asked.url, headers: { ...asked.headers, host: `127.0.0.1:${to}` } }, (said) => {
      if (held) return void said.resume().on('end', held.there);
      const awaited = this.#awaited;
      if (said.statusCode === 200 && awaited?.path.test(asked.url)) answer.once('finish', awaited.done);
      answer.writeHead(said.statusCode, said.headers);
      said.pipe(answer);
    });
    onward.on('error', () => asked.socket.destroy());
    answer.on('close', () => onward.destroy());
    asked.pipe(onward);
  }
  async close() {
    this.#server.closeAllConnections();
    await new Promise((done) => this.#server.close(done));
  }
}
/** The app is connected again, at another address of the same server. */
export async function moves(app, server, address) {
  await server.ask('computers', 'revoke', 'Soak', '--yes');
  const connected = app.ask(['connect', address, '--name', 'Soak']);
  const digits = await until('the app at the door', 60, async () => (await server.ask('computers', 'waiting')).waiting[0]?.digits);
  await server.ask('computers', 'accept', digits, '--same', 'Soak');
  await connected;
}
