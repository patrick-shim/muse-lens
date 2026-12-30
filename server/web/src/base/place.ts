// Where the owner is. The address says it, so that a link, a reload and the buttons of the
// browser work, and the history remembers how far one can go back and forward.
import { useMemo, useSyncExternalStore } from 'react';

/** `at` counts the steps in this window. The rest belongs to the screen that wrote it. */
type Held = { at?: number } & Readonly<Record<string, unknown>>;
type Going = {
  /** The present step changes. The back button does not return to what it was. */
  replace?: boolean;
  /** Kept with the step, to be read again when the owner comes back to it. */
  held?: Readonly<Record<string, unknown>>;
  /** Leaves the page where it is scrolled to. */
  still?: boolean;
};

/** The last step that one can go forward to. A reload keeps it. */
const LAST = 'muselens.last-step';
const last = () => Number(sessionStorage.getItem(LAST) ?? 0);
export const held = () => (history.state ?? {}) as Held;
const step = () => held().at ?? 0;
// A page that was opened anew, as after signing in, has nothing after it.
if (held().at === undefined) {
  history.replaceState({ ...held(), at: 0 }, '');
  sessionStorage.removeItem(LAST);
}

const listeners = new Set<() => void>();
const tell = () => listeners.forEach((listener) => listener());
addEventListener('popstate', tell);

export const here = () => location.pathname + location.search;

export function go(address: string, { replace = false, held: kept = {}, still = false }: Going = {}) {
  // A second press on what is open already is no step.
  const stays = replace || address === here();
  const at = stays ? step() : step() + 1;
  if (stays) history.replaceState({ ...kept, at }, '', address);
  else {
    history.pushState({ ...kept, at }, '', address);
    sessionStorage.setItem(LAST, String(at));
  }
  tell();
  if (!still) scrollTo(0, 0);
}
export const back = () => history.back();
export const forward = () => history.forward();

const now = () => `${step()} ${last()} ${here()}`;
const listen = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};

export function usePlace() {
  const all = useSyncExternalStore(listen, now);
  return useMemo(() => {
    const [at = '0', end = '0', address = ''] = all.split(' ');
    const [path = '', search = ''] = address.split('?');
    return { address, path, query: new URLSearchParams(search), canBack: Number(at) > 0, canForward: Number(at) < Number(end) };
  }, [all]);
}
export type Place = ReturnType<typeof usePlace>;

/** An address of these screens with what is asked for. What is not given is left out. */
export function address(path: string, asked: Readonly<Record<string, string | undefined>> = {}) {
  const query = new URLSearchParams(Object.entries(asked).filter((one): one is [string, string] => Boolean(one[1])));
  return query.size ? `${path}?${query}` : path;
}
