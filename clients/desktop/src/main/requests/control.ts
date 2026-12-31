// How `muselens app` reaches the running app: a local channel that only the owner of this
// computer can open. It lies in the private folder of the app, listens on no network, and
// takes the same requests as the screen, so the same checks and limits hold.
//
// One request per connection, as one line of JSON. The answer is one line, too, except for
// `watch`, which tells every change until the connection ends.
import { randomBytes, randomUUID, timingSafeEqual } from 'node:crypto';
import { mkdirSync, mkdtempSync, renameSync, rmSync, writeFileSync } from 'node:fs';
import { createServer, type Server, type Socket } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { LOWEST } from '../../shared/line';
import type { AppView, ComputerView, MachineReading, Screen } from '../../shared/view';
import type { WindowState } from '../window/presence';
import { parseCommand, parseProfileRequest } from './commands';
import type { Requests } from './requests';
import { say } from '../../shared/words/say';

const REQUEST_BYTES = 64 * 1024;
const REQUEST_TIME = 10_000;
/** The system takes no longer name for a socket. */
const NAME_BYTES = 100;
const SCREENS: readonly string[] = ['collect', 'captions', 'profiles', 'health', 'history', 'settings'] satisfies Screen[];

export type ControlNeeds = {
  /** The private folder of the app. */
  folder: string;
  version: string;
  requests: Requests;
  view(): AppView;
  /** The photos to draw the line by, and what another line would save of them. */
  trial(from?: number): object;
  /** The photos that were not saved lately because nobody was seen in them. */
  dropped(): object;
  machine(): Promise<MachineReading | undefined>;
  /** What each connected computer does, asked of the server now. */
  computers(): Promise<readonly ComputerView[] | undefined>;
  /** Where the picture of each profile is from. */
  faces(): Promise<object>;
  subscribe(listener: (view: AppView) => void): () => void;
  open(screen?: Screen): void;
  window(): WindowState & { server_screen: WindowState };
  /** Every window of the app. */
  putAway(): void;
  quit(): void;
};

const noComputers = () => ({ ok: false, code: 'no_computers', message: say('The server did not tell what each computer does. It does not answer, or it is of an earlier version. Check with muselens app health.') });

const withoutPictures = (value: object) => JSON.stringify(value, (_key, one: unknown) => (typeof one === 'string' && /^(data:|app:)/.test(one) ? undefined : one));

/** The view without pictures, and without the profiles and the computers, which have requests of their own. */
export function plainView(view: AppView): string {
  const { directory: _, computers: _computers, ...rest } = view;
  return withoutPictures(rest);
}

export class Control {
  readonly #needs: ControlNeeds;
  readonly #folder: string;
  readonly #token = randomBytes(32).toString('hex');
  readonly #sockets = new Set<Socket>();
  #server: Server | undefined;
  /** Made only when the usual place has too long a name. */
  #elsewhere: string | undefined;

  constructor(needs: ControlNeeds) {
    this.#needs = needs;
    // Not part of the copies that are kept of the data: see data-copy.ts.
    this.#folder = join(needs.folder, 'Control');
  }

  async start() {
    mkdirSync(this.#folder, { recursive: true, mode: 0o700 });
    const address = this.#address();
    const server = createServer((socket) => this.#serve(socket));
    this.#server = server;
    await new Promise<void>((done, failed) => {
      server.once('error', failed);
      server.listen(address, () => {
        server.off('error', failed);
        done();
      });
    });
    server.on('error', (error) => console.error(error));
    // Written last and in one step: whoever finds it can connect.
    const file = join(this.#folder, 'control.json');
    writeFileSync(`${file}.partial`, JSON.stringify({ address, token: this.#token, pid: process.pid, version: this.#needs.version }), {
      mode: 0o600,
    });
    renameSync(`${file}.partial`, file);
  }

  close() {
    if (!this.#server) return;
    this.#server.close();
    this.#server = undefined;
    rmSync(join(this.#folder, 'control.json'), { force: true });
    if (this.#elsewhere) rmSync(this.#elsewhere, { recursive: true, force: true });
    // An answer that is on its way still arrives. Then the connection ends with the program.
    for (const socket of this.#sockets) socket.unref();
  }

  #address() {
    if (process.platform === 'win32') return `\\\\.\\pipe\\muselens-${randomUUID()}`;
    let address = join(this.#folder, 'app.sock');
    if (Buffer.byteLength(address) > NAME_BYTES) {
      this.#elsewhere = mkdtempSync(join(tmpdir(), 'muselens-'));
      address = join(this.#elsewhere, 'app.sock');
    }
    // Left by a program that ended without closing. Only one copy of the app runs.
    rmSync(address, { force: true });
    return address;
  }

  #serve(socket: Socket) {
    this.#sockets.add(socket);
    socket.on('close', () => this.#sockets.delete(socket));
    socket.on('error', () => socket.destroy());
    socket.setTimeout(REQUEST_TIME, () => socket.destroy());
    let text = '';
    socket.setEncoding('utf8');
    const read = (more: string) => {
      text += more;
      const end = text.indexOf('\n');
      if (end < 0 && text.length <= REQUEST_BYTES) return;
      socket.off('data', read);
      socket.setTimeout(0);
      const request = end < 0 ? undefined : this.#request(text.slice(0, end));
      if (!request) return void socket.end('{"ok":false,"code":"unknown_request"}\n');
      this.#answer(request, socket).catch((error: unknown) => {
        console.error(error);
        socket.end('{"ok":false,"code":"failed"}\n');
      });
    };
    socket.on('data', read);
  }

  /** The request, when it comes from somebody who may read the private folder. */
  #request(line: string): Record<string, unknown> | undefined {
    try {
      const { token, ...request } = JSON.parse(line) as Record<string, unknown>;
      const [given, wanted] = [Buffer.from(String(token)), Buffer.from(this.#token)];
      return given.length === wanted.length && timingSafeEqual(given, wanted) ? request : undefined;
    } catch {
      return undefined;
    }
  }

  async #answer(request: Record<string, unknown>, socket: Socket) {
    const { requests, view, open, quit } = this.#needs;
    const reply = (answer: object) => void socket.end(JSON.stringify(answer) + '\n');
    const unknown = () => reply({ ok: false, code: 'unknown_request' });
    switch (request['ask']) {
      case 'view':
        return void socket.end(`{"ok":true,"view":${plainView(view())}}\n`);
      case 'watch':
        return this.#watch(socket);
      case 'command': {
        const command = parseCommand(request['command']);
        if (!command) {
          requests.unknown(request['command'], 'cli');
          return unknown();
        }
        if (command.type === 'switch-account') {
          // The window that asks would stand where nobody looks.
          if (request['confirmed'] !== true) return reply({ ok: false, code: 'confirmation_needed' });
          command.confirmed = true;
        }
        return reply(await requests.command(command, 'cli'));
      }
      case 'profiles': {
        const wanted = parseProfileRequest(request['request']);
        return wanted ? reply({ ok: true, answer: await requests.profiles(wanted, 'cli') }) : unknown();
      }
      case 'trial': {
        const from = request['from'];
        if (from !== undefined && !(typeof from === 'number' && from >= LOWEST && from <= 1)) return unknown();
        return reply({ ok: true, ...this.#needs.trial(from) });
      }
      case 'dropped':
        return reply({ ok: true, ...this.#needs.dropped() });
      case 'machine': {
        const reading = await this.#needs.machine();
        return reply(reading ? { ok: true, reading } : { ok: false, code: 'failed' });
      }
      case 'computers': {
        const computers = await this.#needs.computers();
        return void socket.end(`${withoutPictures(computers ? { ok: true, computers } : noComputers())}\n`);
      }
      case 'faces':
        return reply({ ok: true, ...(await this.#needs.faces()) });
      case 'open': {
        const screen = request['screen'];
        if (screen !== undefined && !SCREENS.includes(screen as string)) return unknown();
        open(screen as Screen | undefined);
        return reply({ ok: true });
      }
      case 'minimize':
        this.#needs.putAway();
        return reply({ ok: true });
      case 'window':
        return reply({ ok: true, window: this.#needs.window() });
      case 'quit':
        // The connection stays until the program has ended, so the other side knows when.
        socket.write('{"ok":true}\n');
        return quit();
      default:
        return unknown();
    }
  }

  #watch(socket: Socket) {
    let last = '';
    let late = false;
    const tell = (view: AppView) => {
      const now = plainView(view);
      if (now === last) return;
      // A slow reader gets the newest state instead of every old one.
      if (socket.writableNeedDrain) late = true;
      else {
        last = now;
        socket.write(`{"ok":true,"view":${now}}\n`);
      }
    };
    const stop = this.#needs.subscribe(tell);
    socket.on('drain', () => {
      if (late) tell(this.#needs.view());
      late = false;
    });
    socket.on('close', stop);
    socket.resume();
    tell(this.#needs.view());
  }
}
