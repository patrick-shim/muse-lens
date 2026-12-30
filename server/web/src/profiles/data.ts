// One profile by its name, and leaving one out of the list for good.
import { isProblem, type Problem } from 'muselens-ui';
import { useEffect, useState } from 'react';
import type { Profile, ProfileDeletion, ProfilesDeleted } from '../../../generated/web-v1';
import { change, profiles as requests } from '../base/api';

/** The profile that the address names. It may be one that was removed. */
export function useNamed(name: string | null) {
  const [found, setFound] = useState<Profile>();
  useEffect(() => {
    if (!name || found?.username === name) return;
    let wanted = true;
    const look = async (state: string) => (await requests.page(new URLSearchParams({ q: name, ...(state && { state }) }))).profiles.find((one) => one.username === name);
    void look('')
      .then(async (one) => one ?? (await look('archived')))
      .then(
        (one) => wanted && setFound(one),
        (error: unknown) => {
          // The list says it when the server is away.
          if (!isProblem(error)) throw error;
        },
      );
    return () => void (wanted = false);
  }, [name, found]);
  return [found?.username === name ? found : undefined, setFound] as const;
}

export function useForget({ id, version }: Profile, done: () => void) {
  const [plan, setPlan] = useState<ProfileDeletion>();
  const [refused, setRefused] = useState<Problem>();
  const [busy, setBusy] = useState(false);
  const send = async <T,>(path: string, then: (answer: T) => void) => {
    setBusy(true);
    setRefused(undefined);
    try {
      then(await change<T>('POST', `/web/v1/profiles/delete${path}`, { profiles: [{ id, row_version: version }] }));
    } catch (error) {
      if (!isProblem(error)) throw error;
      setRefused(error);
    } finally {
      setBusy(false);
    }
  };
  return {
    plan,
    refused,
    busy,
    look: () => void send<ProfileDeletion>('/plan', setPlan),
    leave: () => setPlan(undefined),
    forget: () => void send<ProfilesDeleted>('', done),
  };
}
