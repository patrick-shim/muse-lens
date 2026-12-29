// What the screens read and send, and what they listen to. The screens themselves only draw.
import { useCallback, useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { isProblem, useProfiles, useNow, type ProfileFilter } from '../../../../../ui/src';
import type { Every } from '../../../../../server/generated/web-v1';
import { MOST_CHOSEN } from '../../shared/view';
import type { AppView, CaptionsView, CaptionSetup, Command, DroppedPhoto, Judgement, MachineReading, Screen, TrialView } from '../../shared/view';
import { ask, bridge, requests } from './bridge';

const codeOf = (error: unknown) => (isProblem(error) ? error.code : 'unknown');

/** A screen, or the form for a new profile on its own. */
export type Place = Screen | 'new-profile';

/** The screen that is open. The menu bar and the command line open one, too. */
export function useScreen() {
  const [{ screen, adding }, set] = useState<{ screen: Screen; adding: boolean }>({ screen: 'collect', adding: false });
  const go = useCallback((to: Place) => set(to === 'new-profile' ? { screen: 'profiles', adding: true } : { screen: to, adding: false }), []);
  useEffect(() => bridge().onScreen(go), [go]);
  return { screen, adding, go };
}

/** Once the server has taken this computer, what comes next stands on the first screen. */
export function useJoined(view: AppView | undefined, next: () => void) {
  const before = useRef(false);
  const waits = view?.engine.joining.needed ?? false;
  const connected = view?.engine.connection === 'connected';
  useEffect(() => {
    if (before.current && !waits && connected) next();
    // Between the two the connection is still looked at.
    before.current = waits || (before.current && !connected);
  }, [waits, connected]);
}

/** Nothing moves while nobody sees the window. */
export const useSeen = () => useEffect(() => bridge().onSeen((seen) => document.documentElement.toggleAttribute('data-unseen', !seen)), []);

/** Escape leads back from a page inside a screen. A dialog, or whatever used the key itself, comes first. */
export function useEscape(on: boolean, back: () => void) {
  const latest = useRef(back);
  latest.current = back;
  useEffect(() => {
    if (!on) return;
    const press = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !event.defaultPrevented && !document.querySelector('dialog[open]')) latest.current();
    };
    window.addEventListener('keydown', press);
    return () => window.removeEventListener('keydown', press);
  }, [on]);
}

/** The readings come by themselves. */
export function useMachine() {
  const [reading, setReading] = useState<MachineReading>();
  useEffect(() => bridge().onMachine(setReading), []);
  return reading;
}

/** A command that is waited for. */
export function useCommand() {
  const [busy, setBusy] = useState(false);
  const run = (command: Command) => {
    setBusy(true);
    void bridge()
      .command(command)
      .finally(() => setBusy(false));
  };
  return { busy, run };
}

/** A window with room to spare shows the way of the photos as large as it was drawn for. */
export function useRoomy() {
  const [query] = useState(() => matchMedia('(min-width: 1360px) and (min-height: 1040px)'));
  return useSyncExternalStore(
    (changed) => {
      query.addEventListener('change', changed);
      return () => query.removeEventListener('change', changed);
    },
    () => query.matches,
  );
}

/** The computers of the captions are asked for again while their screen is open. */
export function useCaptionNews(captions: CaptionsView | undefined, setup: CaptionSetup | undefined, connected: boolean) {
  const known = !!captions;
  const settled = known || setup?.state === 'ready';
  // An Ollama that is started meanwhile is found without a press.
  const every = known ? 10_000 : connected && !settled ? 15_000 : undefined;
  useEffect(() => {
    if (!every) return;
    ask({ type: 'caption-refresh' });
    const timer = setInterval(() => ask({ type: 'caption-refresh' }), every);
    return () => clearInterval(timer);
  }, [every]);
}

/** Several profiles, chosen one after the other. Absent while nobody chooses. */
export function useChosen() {
  const [now, set] = useState<Chosen>();
  const toggle = (name: string, move = false) =>
    set((now) => {
      if (!now) return now;
      const moved = now.moved.filter((one) => one !== name);
      if (now.names.includes(name)) return { ...now, moved, names: now.names.filter((one) => one !== name) };
      return now.names.length < MOST_CHOSEN ? { ...now, names: [...now.names, name], moved: move ? [...moved, name] : moved } : now;
    });
  return {
    now,
    full: (now?.names.length ?? 0) >= MOST_CHOSEN,
    toggle,
    /** It comes one place sooner. */
    sooner: (name: string) =>
      set((now) => {
        const at = now?.names.indexOf(name) ?? 0;
        if (!now || at < 1) return now;
        const names = now.names.filter((one) => one !== name);
        return { ...now, names: [...names.slice(0, at - 1), name, ...names.slice(at - 1)] };
      }),
    /** Of the set that is chosen for. */
    rhythm: (every: Every) => set((now) => now?.set && { ...now, set: { ...now.set, every } }),
    begin: (names: readonly string[] = [], of?: Chosen['set'], was = of && names) => set({ names, moved: [], ...(of ? { set: of } : {}), ...(was ? { was: { names: was, every: of?.every ?? 'two_weeks' } } : {}) }),
    end: () => set(undefined),
  };
}
/** `set`: they are for this set, not to be received now, and `of` another computer. `moved`: from
 * wherever they are. `was`: what there was before the owner began to change it. */
type Chosen = { names: readonly string[]; moved: readonly string[]; set?: { number: number; every: Every; of?: { computer: string; name: string } }; was?: { names: readonly string[]; every: Every } };

/** A choice that is dragged is sent when the hand rests, and shown at once. */
export function useSettled<T>(value: T, send: (value: T) => void): [T, (value: T) => void] {
  const [held, setHeld] = useState<{ value: T; before: string }>();
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const now = JSON.stringify(value);
  useEffect(() => {
    // The program has taken it, or something else changed it.
    if (held && now !== held.before) setHeld(undefined);
  }, [now, held]);
  useEffect(() => () => clearTimeout(timer.current), []);
  return [
    held ? held.value : value,
    (next) => {
      setHeld({ value: next, before: now });
      clearTimeout(timer.current);
      timer.current = setTimeout(() => {
        send(next);
        // Refused: it goes back to what it was.
        timer.current = setTimeout(() => setHeld(undefined), 5_000);
      }, 450);
    },
  ];
}

/** Photos that this computer keeps, read again whenever one of `changes` is another. */
function useKept<T>(read: () => Promise<readonly T[]>, ...changes: readonly unknown[]) {
  const [photos, setPhotos] = useState<readonly T[]>();
  useEffect(() => {
    let live = true;
    void read().then((all) => live && setPhotos(all));
    return () => {
      live = false;
    };
  }, changes);
  return [photos, setPhotos] as const;
}

/** The photos of the last trial. */
export const useTrial = ({ judged = 0, state }: Partial<TrialView>) => useKept<Judgement>(() => bridge().trial(), judged, state)[0] ?? [];

/** The photos that were not saved, and asking for one of them. `now` grows with each of this collection. */
export function useDropped(profiles: AppView['directory'], found: number, now: number) {
  const [photos, setPhotos] = useKept<DroppedPhoto>(() => bridge().dropped(), found, now);
  const [asking, setAsking] = useState(false);
  const [problem, setProblem] = useState<string>();
  /** Whether it is asked for now. */
  const get = async ({ profile, post, slide }: DroppedPhoto) => {
    setProblem(undefined);
    setAsking(true);
    try {
      const known = profiles?.find(({ username }) => username === profile);
      if (!known) {
        setProblem(profiles ? 'not_found' : 'network');
        return false;
      }
      await requests.change('POST', `/${known.id}/skipped/retry`, { posts: [post], slide });
      setPhotos(await bridge().dropped());
      return true;
    } catch (error) {
      setProblem(codeOf(error));
      return false;
    } finally {
      setAsking(false);
    }
  };
  return { photos, asking, problem, get, forget: () => setProblem(undefined) };
}

/** Asking for the posts that the last run left out. */
export function useAgain(profile: number | undefined) {
  const [asked, setAsked] = useState<'asking' | 'done' | { problem: string }>();
  const again = async () => {
    setAsked('asking');
    try {
      // Without names: all of them that may be opened again.
      await requests.change('POST', `/${profile}/skipped/retry`, { posts: [] });
      setAsked('done');
    } catch (error) {
      setAsked({ problem: codeOf(error) });
    }
  };
  return { asked, again };
}

/** The profiles of the server, read again when this app hears of a change and every half minute. */
export function useDirectory({ directory, serverReachable }: AppView) {
  const [search, setSearch] = useState('');
  const [filter, setFilter] = useState<ProfileFilter>('');
  const profiles = useProfiles(requests, search, filter);
  const { read } = profiles;
  const known = directory && JSON.stringify(directory);
  useEffect(() => read(true), [known, serverReachable, read]);
  const now = useNow(30_000);
  useEffect(() => {
    // Another computer or the phone may have changed something too.
    const timer = setInterval(() => read(), 30_000);
    return () => clearInterval(timer);
  }, [read]);
  return { profiles, now: new Date(now), search, setSearch, filter, setFilter };
}
