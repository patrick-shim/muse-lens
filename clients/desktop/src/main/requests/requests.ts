// The one way in for requests: of the screen, the menu and the command line. Each is written
// down with where it came from and how it ended.
import type { Command, CommandAnswer, ProfileAnswer, ProfileRequest } from '../../shared/view';
import { parseCommand } from './commands';
import type { Fields, Log } from '../logs/log';

/** What carries the requests out: `EngineBackend`. */
type Backend = {
  command(command: Command): Promise<CommandAnswer>;
  profiles(request: ProfileRequest): Promise<ProfileAnswer>;
};

/** `server`: the owner pressed it at the server or at another computer. */
export type Source = 'screen' | 'menu' | 'cli' | 'server';

/** What may be written down of a request. The code and the addresses may not. */
function told(command: Command): Partial<Fields> {
  switch (command.type) {
    case 'select-profile':
    case 'switch-profile':
      return { profile: command.name };
    case 'collect-chosen':
    case 'change-chosen':
      return { profile: command.names.join(' ') };
    case 'schedule':
      return { profile: command.names.join(' '), mode: command.every, ...(command.set === undefined ? {} : { slot: command.set }), ...(command.computer === undefined ? {} : { computer: command.computer }) };
    case 'schedule-left':
      return { slot: command.set, mode: command.take ? 'take' : 'end' };
    case 'caption-save':
      return { slot: command.slot, model: command.model };
    case 'caption-remove':
      return { slot: command.slot };
    case 'caption-limit':
      return { seconds: command.seconds };
    case 'caption-choice':
      return { mode: command.mode, order: command.order.join() };
    case 'caption-retry':
      return { photos: command.photos?.join() ?? 'all' };
    case 'caption-name':
    case 'computer-name':
      return { name: command.name };
    case 'order-computer':
      return { computer: command.computer, order: command.order };
    case 'photo-choice':
      return { choice: command.choice, ...(command.from === undefined ? {} : { from: command.from }) };
    case 'speed':
      return { speed: command.speed };
    case 'hours':
      return { on: command.on, ...(command.windows ? { windows: command.windows.map(({ from, to }) => `${from}-${to}`).join() } : {}) };
    case 'day-limit':
    case 'free':
      return { until: typeof command.until === 'number' ? new Date(command.until).toISOString() : command.until };
    case 'photo-trial':
      return { photos: command.count };
    case 'auto-resume':
    case 'notify':
    case 'ticker':
    case 'start-minimized':
    case 'detailed-tracing':
      return { on: command.on };
    case 'log-sending':
      return { on: command.on, level: command.level, keep_mb: command.keep_mb };
    case 'auto-minimize':
      return { minutes: command.minutes };
    case 'server-screen':
      return { screen: command.screen };
    case 'language':
      return { language: command.language };
    case 'theme':
      return { theme: command.theme };
    default:
      return {};
  }
}

export class Requests {
  readonly #backend: Backend;
  readonly #log: Log;

  constructor(backend: Backend, log: Log) {
    this.#backend = backend;
    this.#log = log;
  }

  async command(command: Command, source: Source): Promise<CommandAnswer> {
    const started = Date.now();
    let answer: CommandAnswer;
    try {
      answer = await this.#backend.command(command);
    } catch (error: unknown) {
      console.error(error);
      answer = { ok: false, code: 'failed' };
    }
    // The screen asks for this again and again by itself.
    const silent = command.type === 'caption-refresh' && source === 'screen' && answer.ok;
    if (!silent)
      this.#write(answer.ok, started, {
        code: 'request',
        source,
        request: command.type,
        ...told(command),
        result: answer.ok ? 'done' : (answer.code ?? 'refused'),
      });
    return answer;
  }

  /** Whether the screen will show by itself what became of its request. */
  async screen(value: unknown) {
    const command = parseCommand(value);
    return command ? (await this.command(command, 'screen')).code !== 'failed' : this.unknown(value, 'screen');
  }

  /** Nothing in this app knows such a request. */
  unknown(value: unknown, source: Source) {
    const type = (value as { type?: unknown } | null | undefined)?.type;
    this.#write(false, Date.now(), { code: 'request', source, request: typeof type === 'string' && /^[a-z-]{1,40}$/.test(type) ? type : '?', result: 'unknown_request' });
    return false;
  }

  async profiles(request: ProfileRequest, source: Source): Promise<ProfileAnswer> {
    const started = Date.now();
    const answer = await this.#backend.profiles(request);
    if (request.method !== 'GET') {
      const [, id, ...rest] = request.path.split('/');
      const step = rest.at(-1);
      this.#write(answer.status >= 200 && answer.status < 300, started, {
        code: 'request',
        source,
        request: `profile-${step ?? (id ? 'edit' : 'add')}`,
        profile: (answer.body as { username?: string } | undefined)?.username ?? id,
        result: answer.status,
      });
    }
    return answer;
  }

  #write(good: boolean, started: number, fields: Fields) {
    this.#log.write(good ? 'INFO' : 'WARN', { ...fields, elapsed_ms: Date.now() - started });
  }
}
