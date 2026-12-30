// The changes made in the list itself, and what is said of the last one.
import { useEffect, useState } from 'react';
import type { Profile, ProfilePriority } from '../../../../server/generated/web-v1';
import type { useProfiles } from '../profile-list';
import type { ProfileRequests } from '../requests';
import { asProblem, labelOf, priorityName, said } from './words';
import { say } from '../../words/say';

export type Message = { tone: 'ok' | 'bad'; text: string; undo?: () => void };
export type ProfileChanges = ReturnType<typeof useChanges>;

export function useChanges(
  requests: ProfileRequests,
  list: Pick<ReturnType<typeof useProfiles>, 'read' | 'replace'>,
) {
  const [message, setMessage] = useState<Message>();
  const [busy, setBusy] = useState<ReadonlySet<number>>(new Set());
  useEffect(() => {
    if (!message) return;
    const timer = setTimeout(() => setMessage(undefined), message.undo ? 12_000 : 8_000);
    return () => clearTimeout(timer);
  }, [message]);

  /** A change made in the list itself. */
  const act = async (
    profile: Profile,
    step: 'pause' | 'resume' | 'priority' | 'restore',
    content: { priority?: ProfilePriority },
    done: (answer: Profile) => string,
  ) => {
    if (busy.has(profile.id)) return;
    setBusy((old) => new Set(old).add(profile.id));
    try {
      const answer = await requests.change('POST', `/${profile.id}/${step}`, {
        version: profile.version,
        ...content,
      });
      list.replace(answer);
      setMessage({ tone: 'ok', text: done(answer) });
    } catch (error) {
      const problem = asProblem(error);
      if (problem.profile) list.replace(problem.profile);
      setMessage({ tone: 'bad', text: said(labelOf(profile), problem) });
    } finally {
      setBusy((old) => new Set([...old].filter((id) => id !== profile.id)));
      list.read(true);
    }
  };
  const turn = (profile: Profile, on: boolean) =>
    void act(
      profile,
      on ? 'resume' : 'pause',
      {},
      (p) => on ? say('Collecting {name} is on.', { name: labelOf(p) }) : say('Collecting {name} is off.', { name: labelOf(p) }),
    );
  const prioritize = (profile: Profile, priority: ProfilePriority) =>
    void act(
      profile,
      'priority',
      { priority },
      (p) => say('Priority of {name}: {priority}. It counts from the next collection of all on.', { name: labelOf(p), priority: priorityName(p.priority) }),
    );
  const restore = (profile: Profile) =>
    void act(profile, 'restore', {}, (p) => say('{name} is back, and collecting it is on.', { name: labelOf(p) }));

  return { message, setMessage, busy, turn, prioritize, restore };
}
