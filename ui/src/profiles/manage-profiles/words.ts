// What this screen calls a profile, its priority and a request that was refused.
import type { Profile, ProfilePriority } from '../../../../server/generated/web-v1';
import { ago, count, profileLabel } from '../../words/format';
import { isProblem, type Problem } from '../requests';
import { inEachLanguage } from '../../words/language';
import { requestProblem } from '../../words/words';
import { say } from '../../words/say';

export const PRIORITIES: readonly { value: ProfilePriority; label: string }[] = inEachLanguage(() => [
  { value: 'normal', label: say('Normal') },
  { value: 'high', label: say('High') },
  { value: 'highest', label: say('Highest') },
]);
export const priorityName = (priority: ProfilePriority) =>
  PRIORITIES.find((p) => p.value === priority)!.label;

export const asProblem = (error: unknown) => {
  if (isProblem(error)) return error;
  throw error;
};
export const said = (name: string, problem: Problem) => {
  const words = requestProblem(problem.code);
  return [`${name}: ${words.title}.`, words.doing, words.youCan].filter(Boolean).join(' ');
};

/** Pages of Instagram that belong to no account, although their addresses look like one. */
const NO_ACCOUNT = new Set(['p', 'reel', 'reels', 'tv', 'stories', 'highlights', 'explore', 'accounts', 'direct', 'about', 'legal', 'share', 's', 'web', 'challenge']);
const ADDRESS = /instagram\.com(?:\/(?:stories\/|_u\/)?([^/?#]*)|$)/i;

/** The account in what was typed or pasted: a name, `@name` or the address of its page. Nothing for the address of a post. */
export function accountName(text: string): string {
  const address = ADDRESS.exec(text);
  const name = (address ? (address[1] ?? '') : text).trim().replace(/^@/, '').toLowerCase();
  return address && NO_ACCOUNT.has(name) ? '' : name;
}
export const pasted = (text: string) => (ADDRESS.test(text) && accountName(text)) || text;
/** Why no profile can have this name. `whole`: the owner has finished typing. */
export function nameTrouble(text: string, whole: boolean): string | undefined {
  const name = accountName(text);
  if (!name && ADDRESS.test(text)) return say('This is not the address of a profile. Copy the address from the person\'s profile page, or enter the name.');
  return whole && !/^(?!\.{1,2}$)[a-z0-9._]{1,30}$/.test(name) ? say('An Instagram name has up to 30 English letters, digits, periods and underscores.') : undefined;
}

export const labelOf = (profile: Profile) => profileLabel(profile.username, profile.folder);
/** When it was last looked at to the end. */
export const lastCheck = ({ last_check, photos }: Profile, now?: Date) =>
  last_check ? say('checked {ago}', { ago: ago(new Date(last_check), now) }) : photos > 0 ? say('not collected to the end yet') : say('not collected yet');
export const about = (profile: Profile, now: Date) =>
  [profile.state === 'paused' && say('Off'), say('{count} photo|{count} photos', { count: count(profile.photos) }), lastCheck(profile, now)].filter(Boolean).join(' · ');
