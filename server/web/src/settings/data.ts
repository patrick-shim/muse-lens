// What the server keeps for the computers.
import { useState } from 'react';
import { isProblem, type Problem } from 'muselens-ui';
import type { PasswordChanged, PhotoChoiceChange, PhotoChoiceState, SettingsOfComputers, SpeedChange, SpeedState } from '../../../generated/web-v1';
import { change } from '../base/api';
import { useKept } from '../base/kept';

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
      location.assign('/login?next=/app/settings?view=security');
    } catch (error) {
      if (!isProblem(error)) throw error;
      setRefused(error);
      setBusy(false);
    }
  };
  return { busy, refused, change: ask };
}
