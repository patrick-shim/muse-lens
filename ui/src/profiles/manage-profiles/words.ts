// What this screen calls a profile, its priority and a request that was refused.
import type { Profile, ProfilePriority } from '../../../../server/generated/web-v1';
import { ago, count, profileLabel } from '../../words/format';
import { isProblem, type Problem } from '../requests';
import { requestProblem } from '../../words/words';

export const PRIORITIES: readonly { value: ProfilePriority; label: string }[] = [
  { value: 'normal', label: '보통' },
  { value: 'high', label: '높음' },
  { value: 'highest', label: '가장 높음' },
];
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
  if (!name && ADDRESS.test(text)) return '프로필의 주소가 아닙니다. 그 사람의 프로필 화면에서 주소를 복사하거나 이름을 적어 주세요.';
  return whole && !/^(?!\.{1,2}$)[a-z0-9._]{1,30}$/.test(name) ? '인스타그램 이름은 영문, 숫자, 점, 밑줄로 30자까지입니다.' : undefined;
}

export const labelOf = (profile: Profile) => profileLabel(profile.username, profile.folder);
export const about = (profile: Profile, now: Date) =>
  `${profile.state === 'paused' ? '꺼짐 · ' : ''}${count(profile.photos)}장 · ${profile.last_check ? `${ago(new Date(profile.last_check), now)} 확인` : profile.photos > 0 ? '아직 끝까지 받지 않음' : '아직 수집 전'}`;
