// Why the host did not take a request, as the owner reads it: what is in the way, and what to do.
// Nobody is sent to wait or to look where that would change nothing.
import type { CommandReply } from '../../host/base/contracts';
import type { HostState } from '../../host/base/types';
import { requestProblem } from '../../../../../ui/src/words/words';
import type { CommandAnswer, ProfileAnswer } from '../../shared/view';
import { problemWords } from './engine-view';
import { say } from '../../shared/words/say';

export type Refusal = readonly [words: string, code?: CommandAnswer['code']];

/** Why nothing can be chosen while the server does not answer. */
const unread = () => say('The answer of the server could not be read. Choose again in a moment.');
const away = () => say('The server is away for a moment. Choose again once it is connected.');
export const cutOff = ({ connection }: HostState) => (connection.situation === 'server_unread' ? unread() : away());
/** Words that are no longer true once the server answers. */
export const isCutOff = (said: string | undefined) => said === unread() || said === away();

export const unconnected = (): Refusal => [say('The app is not connected to a server yet. Connect it in Settings and try again.'), 'not_connected'];
/** Why no screen of the server opens. */
export function noScreen({ status, body }: ProfileAnswer): Refusal {
  const code = String((body as { code?: unknown } | null | undefined)?.code);
  if (code === 'app_not_connected') return unconnected();
  if (status !== 401 && !['engine_silent', 'database_unavailable'].includes(code)) return [problemWords('server_lost')];
  const { title, youCan } = requestProblem(status === 401 ? 'app_refused' : code);
  return [`${title}. ${youCan}`];
}
const ours = () => say('The app could not do this. The problem is in the app, and the collected photos stay as they are. Try once more, and if it happens again, make a diagnostic report on the Status screen.');

export function whyNot(state: HostState, code: CommandReply['code']): Refusal {
  const { connection, recovery, mode, profiles, selectedProfile } = state;
  switch (code) {
    case 'busy':
      return [say('The last thing is still being finished. Try again in a few seconds.')];
    case 'browser_quarantined':
      return [say('The Instagram page has stopped and cannot be used any more. Quit the app and open it again. The collected photos stay as they are.')];
    case 'account_switch_failed':
      return [say('It could not sign out of the current account. Try once more.')];
  }
  if (!connection.bootstrapSelected) return unconnected();
  switch (code) {
    case 'configuration':
      if (connection.phase === 'error') return [say('The server is not reached. Try again once it is connected.')];
      if (connection.phase !== 'ready') return [say('The server is being connected. Try again in a few seconds.')];
      if (recovery.current?.disposition === 'cancelled') return [say('The work was cancelled on the server. Choose the profile again to collect it anew.')];
      if (recovery.current) return [say('The server has not finished the last work yet. Try again in a moment, or choose another profile first.')];
      if (mode === 'one' && !profiles.some(({ username }) => username === selectedProfile)) return [say('The chosen profile is not among those that can be collected now. Choose a profile again.')];
      return [ours()];
    default:
      return [ours()];
  }
}
