// Which posts are collected and how often a photo is tried. The server keeps each version of
// these rules, so any earlier one can be used again.
import { useState } from 'react';
import type { Configuration, ConfigurationRevision } from '../../../generated/web-v1';
import { change } from '../base/api';
import { useKept } from '../base/kept';
import { isProblem, type Problem } from 'muselens-ui';

/** The part of the rules that this page changes. The rest goes back as it came. */
export type Rules = {
  selection: { date_from: string | null; date_to: string | null };
  run: { scan_post_limit: number };
  retries: { download: number };
  publication: { calendar_timezone: string };
};
export const rulesOf = ({ document }: Pick<Configuration, 'document'>) => document as Rules;

const ADDRESS = '/web/v1/configuration';

export function useRules() {
  const { facts, problem, read, refused, send, busy } = useKept<Configuration>(ADDRESS);
  const [saving, setSaving] = useState(false);
  const [failed, setFailed] = useState<Problem>();
  /** The version in use, with another part, becomes a new version and is used from then on. */
  const save = async (part: Rules, note: string) => {
    if (!facts) return false;
    const old = facts.document as Record<string, Record<string, unknown>>;
    const document = Object.fromEntries(
      Object.entries(old).map(([name, group]) => [name, Object.hasOwn(part, name) ? { ...group, ...part[name as keyof Rules] } : group]),
    );
    setSaving(true);
    setFailed(undefined);
    try {
      const made = await change<ConfigurationRevision>('POST', ADDRESS, { document, note });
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
