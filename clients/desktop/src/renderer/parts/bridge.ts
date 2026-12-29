import { useEffect, useState } from 'react';
import { profileRequests } from '../../../../../ui/src';
import type { AppView, Bridge, Command } from '../../shared/view';

export const bridge = () => (window as unknown as { muselens: Bridge }).muselens;
export const platform = () => bridge().platform;
/** What the computer in use is called on its own screens. */
export const here = () => (platform() === 'windows' ? '이 PC' : '이 Mac');
export const ask = (command: Command) => void bridge().command(command);

/** What the screens ask the server about profiles. */
export const requests = profileRequests((method, path, body) =>
  bridge().profiles({ method, path, ...(body ? { body: body as Record<string, unknown> } : {}) }),
);

export function useView() {
  const [view, setView] = useState<AppView>();
  useEffect(() => {
    let live = true;
    const stop = bridge().subscribe(setView);
    void bridge()
      .view()
      .then((first) => live && setView((newer) => newer ?? first));
    return () => {
      live = false;
      stop();
    };
  }, []);
  return view;
}

/** A shortcut as this system writes it. */
export const keysOf = (key: string) => (platform() === 'mac' ? `⌘ ${key === 'Enter' ? 'Return' : key}` : `Ctrl+${key}`);
