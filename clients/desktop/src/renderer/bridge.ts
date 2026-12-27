import { useEffect, useState } from 'react';
import type { AppView, Bridge, Command } from '../shared/view';

export const bridge = () => (window as unknown as { muselens: Bridge }).muselens;
export const ask = (command: Command) => void bridge().command(command);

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
