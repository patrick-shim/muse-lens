// How the updates of this app ended: what came in, what went back and why. The engine tells of the
// last one only, in `last.json`, so this keeps the ones before.
import { readFileSync, renameSync, writeFileSync } from 'node:fs';
import type { UpdateEnd } from '../../shared/view';
import { inEachLanguage } from '../../../../../ui/src/words/language';
import { say } from '../../shared/words/say';

export type Problem =
  | 'not_genuine' | 'no_space' | 'not_allowed' | 'needs_administrator' | 'not_installed' | 'did_not_start' | 'no_server' | 'closed' | 'cannot_move';
/** How the last update ended, written by the engine. */
export type Last = { build: number; version: string; problem: Problem | null; at: string; failures: number };
/** `stayed`: not even the way back worked, so the new version runs on. */
type Kept = Last & { stayed?: boolean };

export const WHY = inEachLanguage((): Record<Problem, string> => ({
  not_genuine: say('The file that came was not the published one.'),
  no_space: say('There was not enough free space on the disk.'),
  not_allowed: say('The computer did not let the app be changed. On a Mac, allow App Management in System Settings under Privacy & Security.'),
  needs_administrator: say('Windows asked for administrator rights for the updater, so it could not start. Download the installer and run it once yourself.'),
  not_installed: say('The new version could not be installed.'),
  did_not_start: say('The new version did not open.'),
  no_server: say('The new version could not reach the server.'),
  closed: say('The new version was closed before the check had ended.'),
  cannot_move: say('The app has to be in the Applications folder to update itself.'),
}));
/** With these the new version was in place already, and the one before came back. */
const CAME_BACK: readonly Problem[] = ['did_not_start', 'no_server', 'closed'];
const KEPT = 10;

export function read<T>(path: string): T | undefined {
  try {
    return JSON.parse(readFileSync(path, 'utf8')) as T;
  } catch {
    return undefined;
  }
}
/** Readers see the old file or the new one, never a part. */
export function note(path: string, text: string) {
  try {
    writeFileSync(`${path}.partial`, text);
    renameSync(`${path}.partial`, path);
  } catch (error: unknown) {
    console.error(error);
  }
}

/** One end in words. A package that could not even be read has no version. */
export function ended({ version, problem, at, stayed }: Kept): UpdateEnd {
  const name = version ? say('version {version}', { version }) : say('the new version');
  const time = Date.parse(at);
  if (!problem) return { worked: true, at: time, title: say('Changed to {name}', { name }), text: say('It was checked that the server is reached.') };
  const title = stayed ? say('It could not go back from {name}, so that stays in use', { name }) : CAME_BACK.includes(problem) ? say('It went back from {name} to the version before', { name }) : say('It could not change to {name}', { name });
  return { worked: false, at: time, title, text: WHY[problem] };
}

export class UpdateHistory {
  readonly #path: string;
  #list: Kept[] | undefined;

  constructor(path: string) {
    this.#path = path;
  }

  /** The newest first. */
  get list(): readonly UpdateEnd[] {
    return this.#all().map(ended);
  }

  /** `running` is the build of this app. */
  add(last: Last, running: number) {
    const list = this.#all();
    if (!whole(last) || list.some(({ at }) => at === last.at)) return;
    this.#list = [{ ...last, stayed: !!last.problem && last.build === running }, ...list].slice(0, KEPT);
    note(this.#path, JSON.stringify(this.#list));
  }

  #all(): Kept[] {
    if (this.#list) return this.#list;
    const kept = read<unknown>(this.#path);
    return (this.#list = Array.isArray(kept) ? kept.filter(whole) : []);
  }
}
/** The file may be damaged, or from a version that knew other reasons. */
function whole(value: unknown): value is Kept {
  const last = value as Partial<Last> | null;
  return typeof last?.version === 'string' && typeof last.build === 'number' && !Number.isNaN(Date.parse(last.at ?? '')) && (!last.problem || last.problem in WHY);
}
