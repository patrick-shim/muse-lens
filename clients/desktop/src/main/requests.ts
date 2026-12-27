// The one way in for requests: of the screen, the menu and the command line. Each is written
// down with where it came from and how it ended.
import type { Command, CommandAnswer, ProfileAnswer, ProfileRequest } from '../shared/view';
import type { Fields, Log } from './log';

/** What carries the requests out: `EngineBackend`. */
type Backend = {
  command(command: Command): Promise<CommandAnswer>;
  profiles(request: ProfileRequest): Promise<ProfileAnswer>;
};

export type Source = 'screen' | 'menu' | 'cli';

/** What may be written down of a request. The code and the addresses may not. */
function told(command: Command): Partial<Fields> {
  switch (command.type) {
    case 'select-profile':
      return { profile: command.name };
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
      return { name: command.name };
    case 'photo-choice':
      return { choice: command.choice, ...(command.from === undefined ? {} : { from: command.from }) };
    case 'speed':
      return { speed: command.speed };
    case 'photo-trial':
      return { photos: command.count };
    case 'auto-resume':
    case 'notify':
    case 'ticker':
      return { on: command.on };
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
