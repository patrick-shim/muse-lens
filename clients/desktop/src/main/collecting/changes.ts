// The requests that change a setting of this app, a rule of the library or a caption computer.
// Each function answers only what is its own, and at once: whoever asks next must not wait for it.
import type { Host } from '../../host/base/types';
import type { AppView, Command, CommandAnswer } from '../../shared/view';
import type { CaptionChanges } from '../captions/caption-changes';
import type { AppSettingValues } from '../server/app-settings';
import { changePace, type Library } from '../server/library';
import { problemWords } from './engine-view';
import { DONE, nothing } from './orders';
import { cutOff } from './refusals';
import type { Rest } from './rest';
import type { Said } from './said';

type Answer = Promise<CommandAnswer> | undefined;

export function changesSetting(command: Command, set: <N extends keyof AppSettingValues>(name: N, value: AppSettingValues[N]) => CommandAnswer): CommandAnswer | undefined {
  switch (command.type) {
    case 'auto-resume':
      return set('auto_resume', command.on);
    case 'notify':
      return set('notify', command.on);
    case 'ticker':
      return set('ticker', command.on);
    case 'start-minimized':
      return set('start_minimized', command.on);
    case 'auto-minimize':
      return set('auto_minimize', command.minutes);
    case 'log-sending': {
      const { on, level, keep_mb } = command;
      if (on !== undefined) set('send_logs', on);
      if (level !== undefined) set('log_level', level);
      if (keep_mb !== undefined) set('log_keep_mb', keep_mb);
      return DONE;
    }
    case 'language':
      return set('language', command.language);
    case 'theme':
      return set('theme', command.theme);
    case 'detailed-tracing':
      return set('detailed_tracing', command.on);
    default:
      return undefined;
  }
}

export type LibraryParts = { library: Library; host: () => Host | undefined; said: Said; rest: Rest };

/** `back`: the way back from this change, or what to say when it is one. */
export function changesLibrary(command: Command, back: AppView['undo'] | string, parts: LibraryParts): Answer {
  switch (command.type) {
    case 'photo-choice':
      return changesChoice(command, back, parts);
    case 'speed':
    case 'day-limit':
    case 'count-anew':
    case 'hours':
    case 'free':
    case 'begin-now':
      return changesPace(command, back, parts);
    default:
      return undefined;
  }
}

async function changesChoice({ choice, from }: Extract<Command, { type: 'photo-choice' }>, back: AppView['undo'] | string, parts: LibraryParts) {
  const { library, said } = parts;
  if (!library.choice) await library.begin();
  if (!library.choice) return unread(parts);
  if (library.choosing) return nothing();
  const refused = await library.choose(choice, from);
  return refused ? said.refuse(refused) : said.taken(back);
}

async function changesPace(command: Parameters<typeof changePace>[1], back: AppView['undo'] | string, parts: LibraryParts) {
  const { library, said, rest } = parts;
  if (!library.speed) await library.begin();
  if (!library.speed) return unread(parts);
  if (library.speeding) return nothing();
  const refused = await changePace(library, command);
  if (refused) return said.refuse(refused);
  rest.over();
  return said.taken(back);
}

/** The server was asked and did not tell: it is away, or knows no such choice. */
function unread({ library, host, said }: LibraryParts): CommandAnswer {
  const state = host()?.controller.state;
  if (state?.connection.phase === 'error') return said.refuse(cutOff(state));
  return library.behind ? said.refuse(problemWords('server_behind')) : nothing();
}

export function changesCaptionComputer(command: Command, captions: CaptionChanges, host: Host | undefined, changed: () => void): Answer | CommandAnswer {
  switch (command.type) {
    case 'caption-name':
      void captions.name(command.address, command.name);
      return DONE;
    case 'caption-accept':
      return captions.accept(command.address, command.model).then((answer) => answer ?? nothing());
    case 'caption-decline':
      return captions.decline(command.address).then((done) => (done ? DONE : nothing()));
    case 'caption-retry': {
      const program = host?.captions;
      if (!program || (command.photos === null && !program.report()?.given_up_total)) return nothing();
      const asked = program.retry(command.photos);
      changed();
      return asked ? DONE : nothing();
    }
    default:
      return undefined;
  }
}
