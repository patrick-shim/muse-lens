// What the server keeps for the computers. One address each: what holds now, and a change of it.
import { useEffect, useRef, useState } from 'react';
import { isProblem, useSpaced, type Problem } from 'muselens-ui';
import type { PasswordChanged, PhotoChoiceChange, PhotoChoiceState, SettingsOfComputers, SpeedChange, SpeedState } from '../../../generated/web-v1';
import { change, get } from '../base/api';

/** The answer to a change is what holds after it. */
function useKept<T>(address: string) {
  const [facts, setFacts] = useState<T>();
  const [problem, setProblem] = useState<Problem>();
  const [refused, setRefused] = useState<Problem>();
  const [waiting, setWaiting] = useState(0);
  const line = useRef<Promise<unknown>>(Promise.resolve());
  const attempt = async (asks: () => Promise<T>, tell: (problem: Problem | undefined) => void) => {
    try {
      setFacts(await asks());
      setProblem(undefined);
      tell(undefined);
      return true;
    } catch (error) {
      if (!isProblem(error)) throw error;
      tell(error);
      return false;
    }
  };
  // In one line with the changes, so that no earlier answer comes after a later one.
  const inLine = (asks: () => Promise<boolean>) => {
    const next = line.current.then(asks);
    line.current = next;
    return next;
  };
  const read = useSpaced(async () => void (await inLine(() => attempt(() => get<T>(address), setProblem))));
  useEffect(() => read(), [read]);
  const send = async (body: Record<string, unknown>) => {
    setWaiting((all) => all + 1);
    const done = await inLine(() => attempt(() => change<T>('POST', address, body), setRefused));
    setWaiting((all) => all - 1);
    // Something is not as the page showed it.
    if (!done) read();
  };
  return { facts, problem, refused, busy: waiting > 0, read, send };
}

export function useSettings() {
  const speed = useKept<SpeedState>('/web/v1/speed');
  const photos = useKept<PhotoChoiceState>('/web/v1/photo-choice');
  const apps = useKept<SettingsOfComputers>('/web/v1/app-settings');
  return {
    speed: { ...speed, change: (asked: SpeedChange) => void speed.send({ change: asked }) },
    photos: { ...photos, change: (asked: PhotoChoiceChange) => void photos.send({ change: asked }) },
    apps: {
      ...apps,
      /** Without a computer for all of them. `null` leaves it to the next place. */
      change: (name: string, value: unknown, computer?: string) =>
        void apps.send({ settings: { [name]: value }, ...(computer ? { computer } : {}) }),
    },
  };
}
export type SettingsNow = ReturnType<typeof useSettings>;

/** Every session ends with the password, so a new one leads to signing in. */
export function usePassword() {
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState<Problem>();
  const ask = async (current: string, next: string) => {
    setBusy(true);
    try {
      await change<PasswordChanged>('POST', '/web/v1/password', { current, new: next });
      location.assign('/login?next=/app/settings');
    } catch (error) {
      if (!isProblem(error)) throw error;
      setRefused(error);
      setBusy(false);
    }
  };
  return { busy, refused, change: ask };
}
