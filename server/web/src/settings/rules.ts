// Which posts are collected and how often a photo is tried. The server keeps each version of
// these rules, so any earlier one can be used again.
import { useState } from 'react';
import type { Configuration, ConfigurationRevision } from '../../../generated/web-v1';
import { change, get } from '../base/api';
import { useKept } from '../base/kept';
import { isProblem, type Problem } from 'muselens-ui';

/** The part of the rules that this page changes. The rest stays as it is on the server. */
export type Rules = {
  selection: { date_from: string | null; date_to: string | null };
  run: { scan_post_limit: number };
  retries: { download: number };
  publication: { calendar_timezone: string };
};
export const rulesOf = ({ document }: Pick<Configuration, 'document'>) => document as Rules;

/** What stands in the fields of the page, and nothing else of the rules. */
const FIELDS = [
  ['selection', 'date_from'],
  ['selection', 'date_to'],
  ['run', 'scan_post_limit'],
  ['retries', 'download'],
  ['publication', 'calendar_timezone'],
] as const;
type Groups = Record<string, Record<string, unknown>>;

/** The rules with the fields that differ between what the page showed and what it asks for. */
export function changedIn(now: Rules, shown: Rules, asked: Rules): Rules {
  const made = structuredClone(now) as Groups;
  for (const [group, field] of FIELDS) {
    const value = (asked as Groups)[group]![field];
    if (value !== (shown as Groups)[group]![field]) made[group]![field] = value;
  }
  return made as Rules;
}

const ADDRESS = '/web/v1/configuration';

export function useRules() {
  const { facts, problem, read, refused, send, busy } = useKept<Configuration>(ADDRESS);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState<Problem>();
  /** The version in use with these changes becomes a new version. It is read anew before, because the
   * photos to save make a version of the same rules, here, in another window or in an app. */
  const save = async (asked: Rules, note: (made: Rules) => string) => {
    if (!facts) return false;
    setSaving(true);
    setFailed(undefined);
    try {
      const document = changedIn(rulesOf(await get<Configuration>(ADDRESS)), rulesOf(facts), asked);
      const made = await change<ConfigurationRevision>('POST', ADDRESS, { document, note: note(document) });
      return await send({}, `/${made.id}/activate`);
    } catch (error) {
      if (!isProblem(error)) throw error;
      setFailed(error);
      read();
      return false;
    } finally {
      setSaving(false);
    }
  };
  const use = (revision: ConfigurationRevision) => send({}, `/${revision.id}/activate`);
  return { facts, problem, refused: failed ?? refused, busy: busy || saving, read, save, use };
}
export type RulesNow = ReturnType<typeof useRules>;
