// What the owner is notified of: only what does not pass by itself, once it has lasted as long as
// `server/crates/core/src/base/situations.rs` says, and not again until it was over for a while.
// Everything else is on the screens and in the log.
import { PROBLEMS, TOLD_AFTER } from '../../../../../server/generated/situations';
import { serverProblem, situation, type Situation } from '../../../../../ui/src/words/words';
import type { AppView, Screen } from '../../shared/view';
import { isFields, readSmall, writeSmall } from '../base/small-file';

const MINUTE = 60_000;
/** What comes back sooner is still the same matter. */
const OVER = 60 * MINUTE;
/** Between two looks. A computer that slept saw nothing of what lies between them. */
const MOST = 2 * MINUTE;

type Cause = { key: string; after: number; title: string; body: string; screen: Screen };
export type Notice = Pick<Cause, 'key' | 'title' | 'body' | 'screen'>;

/** The run, the server and its list of problems can all mean the same thing. */
const SAME: Readonly<Record<string, string>> = {
  network: 'server', server_away: 'server', server_lost: 'server', server_starting: 'server', database_away: 'server',
  storage_away: 'archive', storage_lost: 'archive',
};
const said = (name: Situation) => {
  const { title, doing, youCan } = situation(name);
  return { title, body: youCan ?? doing };
};

/** What is wrong now. No name of a profile is in it, as everybody sees a notification. */
export function causes({ run, health }: Pick<AppView, 'run' | 'health'>): Cause[] {
  const found: Cause[] = [];
  // Whatever could go on by itself has been tried when the work asks for its owner. It also waits
  // for room by itself, but only the owner can make some.
  if (run.state === 'needs_you' || (run.state === 'waiting' && run.situation === 'disk_full')) {
    const name = run.situation ?? 'sign_in';
    found.push({ key: SAME[name] ?? `run:${name}`, after: 0, ...said(name), screen: 'collect' });
  }
  const trouble = health?.trouble;
  if (trouble && TOLD_AFTER[trouble] !== undefined) found.push({ key: SAME[trouble]!, after: TOLD_AFTER[trouble], ...said(trouble), screen: 'health' });
  for (const problem of health?.problems ?? []) {
    // The server says it itself, so that one with a new problem reaches an app from before it.
    const after = problem.said ? problem.said.told_after : Object.hasOwn(PROBLEMS, problem.kind) ? PROBLEMS[problem.kind].toldAfter : null;
    if (typeof after !== 'number') continue;
    // Without the NAS its check fails too, which is no other matter.
    if (problem.kind === 'archive_check_failed' && health!.problems.some(({ kind }) => kind === 'archive')) continue;
    const { title, text } = serverProblem({ ...problem, username: null });
    found.push({ key: SAME[problem.kind] ?? problem.kind, after, title, body: text, screen: 'health' });
  }
  return found;
}

export class Alarms {
  /** How long each cause has lasted while the app looked. */
  readonly #lasts = new Map<string, number>();
  /** What was told, and when it was last there. */
  readonly #told: Map<string, number>;
  #looked: number | undefined;

  /** Without a path nothing outlives the app. */
  constructor(
    readonly notify: (notice: Notice) => void,
    readonly path?: string,
  ) {
    const { told } = path ? readSmall(path) : {};
    this.#told = new Map(isFields(told) ? Object.entries(told).filter((entry): entry is [string, number] => typeof entry[1] === 'number') : []);
  }

  /** Call at every change, and now and then. */
  look(view: Pick<AppView, 'run' | 'health'>, now = Date.now()) {
    const passed = Math.min(Math.max(0, now - (this.#looked ?? now)), MOST);
    this.#looked = now;
    const found = new Map<string, Cause>();
    // The first one of a kind is the one that is told.
    for (const cause of causes(view)) {
      const before = found.get(cause.key);
      if (!before || cause.after < before.after) found.set(cause.key, cause);
    }
    for (const cause of found.values()) {
      const lasted = this.#lasts.has(cause.key) ? this.#lasts.get(cause.key)! + passed : 0;
      this.#lasts.set(cause.key, lasted);
      if (this.#told.has(cause.key)) this.#told.set(cause.key, now);
      else if (lasted >= cause.after * MINUTE) {
        this.#told.set(cause.key, now);
        this.#keep();
        this.notify({ key: cause.key, title: cause.title, body: cause.body, screen: cause.screen });
      }
    }
    // Without an answer of the server nobody knows whether its problems are gone.
    const known = !!view.health && !view.health.trouble;
    const works = ['working', 'done'].includes(view.run.state);
    for (const key of new Set([...this.#lasts.keys(), ...this.#told.keys()])) {
      if (found.has(key)) continue;
      const ofRun = key.startsWith('run:');
      // A server from before this tells nothing, but work that goes on needs it and its archive.
      if (!ofRun && !known && !(works && !view.health && ['server', 'archive'].includes(key))) continue;
      this.#lasts.delete(key);
      const last = this.#told.get(key);
      // The owner started the work again. When it stops once more, that is news.
      const over = ofRun ? works : last !== undefined && now - last >= OVER;
      if (over && this.#told.delete(key)) this.#keep();
    }
  }

  #keep() {
    if (this.path) writeSmall(this.path, { told: Object.fromEntries(this.#told) });
  }
}
