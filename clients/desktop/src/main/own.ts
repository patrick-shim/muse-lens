// What this app itself keeps, beside what the host and the server keep.
import { mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';

export type OwnSettings = {
  autoResume: boolean;
  notify: boolean;
  ticker: boolean;
  /** Work was going on when the app was last seen, and the owner had not stopped it. */
  working: boolean;
  /** Names of the caption computers by their address. */
  names: Record<string, string>;
};

const DEFAULTS: OwnSettings = { autoResume: false, notify: true, ticker: true, working: false, names: {} };

/** A small file of JSON that nothing depends on: unreadable is the same as empty. */
export function readFile<T>(path: string): Partial<T> {
  try {
    const value = JSON.parse(readFileSync(path, 'utf8')) as unknown;
    return typeof value === 'object' && value !== null ? (value as Partial<T>) : {};
  } catch {
    return {};
  }
}
export function writeFile(path: string, value: unknown) {
  try {
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(`${path}.next`, JSON.stringify(value), { mode: 0o600 });
    renameSync(`${path}.next`, path);
  } catch (error) {
    console.error('Not written', error);
  }
}

export class Own {
  #now: OwnSettings;

  /** Without a path nothing outlives the app. */
  constructor(readonly path?: string) {
    const kept = path ? readFile<OwnSettings>(path) : {};
    this.#now = {
      autoResume: kept.autoResume === true,
      notify: kept.notify !== false,
      ticker: kept.ticker !== false,
      working: kept.working === true,
      names: { ...DEFAULTS.names, ...kept.names },
    };
  }
  get settings(): Readonly<OwnSettings> {
    return this.#now;
  }
  change(patch: Partial<OwnSettings>) {
    const next = { ...this.#now, ...patch };
    if (JSON.stringify(next) === JSON.stringify(this.#now)) return;
    this.#now = next;
    if (this.path) writeFile(this.path, next);
  }
  name(address: string, name: string) {
    const { [address]: _, ...others } = this.#now.names;
    this.change({ names: name ? { ...others, [address]: name } : others });
  }
}
