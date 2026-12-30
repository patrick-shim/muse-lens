// The settings of this app. The server keeps them for each computer, and the generated list
// says which there are. The app works from its own copy: a change counts here at once and goes
// to the server when there is one, and what the server says later replaces the rest.
import { randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { setTimeout as sleep } from 'node:timers/promises';
import { isDeepStrictEqual } from 'node:util';
import { APP_SETTINGS, type AppSettingName } from '../../../../../server/generated/app-settings';
import type { AppSettings as Answer, AppSettingsChange, AppSettingWish, CaptionComputers } from '../../../../../server/generated/web-v1';
import { BEFORE, FIRST, speak } from '../../../../../ui/src/words/language';
import type { AppView } from '../../shared/view';
import { modelName, ownAddress } from '../../host/base/chosen';
import { ticks } from '../../host/base/ticks';
import type { AskServer } from './server-routes';
import { isFields, readSmall, writeSmall, type Fields, type Unreadable } from '../base/small-file';

/** One of a few values, or a list with a rule of its own. */
type ValueOf<S> = S extends { values: readonly (infer V)[] } ? V : S extends { kind: string } ? string : CaptionComputers;
export type AppSettingValues = { [N in AppSettingName]: ValueOf<(typeof APP_SETTINGS)[N]> };
const NAMES = Object.keys(APP_SETTINGS) as AppSettingName[];
const accepts = (name: AppSettingName, value: unknown) => {
  const setting = APP_SETTINGS[name];
  if ('values' in setting) return (setting.values as readonly unknown[]).includes(value);
  if (!('kind' in setting)) return isCaptionComputers(value);
  return setting.kind === 'model' ? modelName(value) : ownAddress(value);
};
/** What every request reads. Whether an address may be used is asked again when it is saved. */
function isCaptionComputers(value: unknown): value is CaptionComputers {
  if (!isFields(value)) return false;
  const { computers, mode, order, limit } = value;
  return (
    Array.isArray(computers) &&
    computers.every((one) => isFields(one) && [one.name, one.address, one.model].every((text) => typeof text === 'string')) &&
    ['auto', 'own', 'chosen'].includes(mode as string) &&
    Array.isArray(order) &&
    order.every((address) => typeof address === 'string') &&
    (limit === null || Number.isInteger(limit))
  );
}

const DEFAULTS = { ...Object.fromEntries(NAMES.map((name) => [name, APP_SETTINGS[name].default])), language: FIRST } as unknown as AppSettingValues;

/** The names on the screen, which are also those of the files from before the server had them. */
const SHOWN = {
  theme: 'theme',
  language: 'language',
  autoResume: 'auto_resume',
  notify: 'notify',
  ticker: 'ticker',
  startMinimized: 'start_minimized',
  autoMinimize: 'auto_minimize',
  detailedTracing: 'detailed_tracing',
} as const satisfies Record<keyof AppView['settings'], AppSettingName>;
export const shown = (values: AppSettingValues = DEFAULTS) =>
  Object.fromEntries(Object.entries(SHOWN).map(([name, setting]) => [name, values[setting]])) as AppView['settings'];

/** The versions that kept them in those files began with these. */
const DEFAULTS_BEFORE: AppSettingValues = { ...DEFAULTS, auto_resume: false };
/** Whether a version without a language wrote it. A new app has nothing yet. */
const withoutLanguage = (kept: Fields) => Object.entries(kept).some(([name, value]) => name !== 'language' && value !== undefined) && kept['language'] === undefined;

/** What the versions kept in two files before the server had it. The first is also `Own`'s. */
export function settingsBefore(own: string, preferences: string): Fields {
  let host: unknown;
  try {
    host = JSON.parse(readFileSync(preferences, 'utf8'));
  } catch {
    // The host tells it if it cannot read its own file. Without one this app is new.
  }
  const { theme, extensiveTracing } = isFields(host) ? host : {};
  return { ...readSmall(own), theme, detailedTracing: extensiveTracing };
}

const good = ({ status, body }: { status: number; body?: unknown }): Answer | undefined =>
  status === 200 && isFields(body) && typeof body.computer === 'string' && isFields(body.settings) ? (body as unknown as Answer) : undefined;

/** How long work waits for the settings, and how long between two questions. */
const MOST = 30_000;
const PAUSE = 2_000;
type Waiting = {
  /** Whether the owner still wants the work. */
  holds?: () => boolean;
  /** They did not come at once. */
  late?: () => void;
  most?: number;
  pause?: number;
};

/** The name of the file in the folder of the app. */
export const SETTINGS = 'settings.json';
/** The language that was kept last. The file is only looked at, as nobody can be told yet of one that is damaged. */
export function keptLanguage(path: string): AppSettingValues['language'] | undefined {
  try {
    const { settings }: Fields = JSON.parse(readFileSync(path, 'utf8'));
    if (!isFields(settings)) return undefined;
    if (withoutLanguage(settings)) return BEFORE;
    const held = isFields(settings['language']) && settings['language']['value'];
    return APP_SETTINGS.language.values.find((known) => known === held);
  } catch {
    return undefined;
  }
}

export class AppSettings {
  #values = { ...DEFAULTS };
  /** Chosen for this computer, not followed from all computers or from the default. */
  #own = new Set<AppSettingName>();
  /** What the server does not have yet, the newest change of each setting. */
  #unsent = new Map<string, AppSettingWish>();
  /** Which computer this was for the server when it last answered. */
  #computer: string | null = null;
  /** Counts the connections that were asked for. */
  #connections = 0;
  /** The server that this computer was connected to last has not told its settings yet. */
  #due: boolean;
  /** The server that answers now does not know these. The next one may. */
  readonly #refused = new Set<string>();
  /** The server knows no settings of apps at all. */
  #unknown = false;
  /** Told by the server since the app began. */
  readonly #heard = new Set<string>();
  readonly #complained = new Set<string>();
  #asking: Promise<void> | undefined;
  #again = false;
  /** Called with what is not as it was before. */
  changed: (names: AppSettingName[]) => void = () => undefined;

  /** Without a path nothing outlives the app. `earlier` is what was kept before there was this file. */
  constructor(
    readonly path?: string,
    readonly ask?: AskServer,
    earlier: () => Fields = () => ({}),
    unreadable: Unreadable = () => undefined,
  ) {
    // Without a server to ask there is none to wait for.
    this.#due = ask !== undefined;
    let lost = false;
    const told: Unreadable = (instead, aside) => {
      lost = instead === 'lost';
      unreadable(instead, aside);
    };
    const kept = path ? readSmall(path, told) : {};
    if (isFields(kept.settings)) {
      if (withoutLanguage(kept.settings)) this.#set('language', BEFORE, false);
      for (const [name, held] of Object.entries(kept.settings)) if (isFields(held)) this.#set(name, held.value, held.own === true);
      if (isFields(kept.unsent))
        for (const [name, wish] of Object.entries(kept.unsent))
          if (isFields(wish) && typeof wish.request_id === 'string') this.#unsent.set(name, { request_id: wish.request_id, value: wish.value });
      this.#computer = typeof kept.computer === 'string' ? kept.computer : null;
      if (this.#computer !== null && kept.due !== true) this.#due = false;
      return;
    }
    // The server has them. What an earlier version kept is older, and would count as a choice.
    if (lost) {
      this.#write();
      return;
    }
    const before = earlier();
    if (withoutLanguage(before)) this.#set('language', BEFORE, false);
    // Nobody can tell a default that was chosen from one that was never touched.
    for (const [name, setting] of Object.entries(SHOWN)) if (before[name] !== DEFAULTS_BEFORE[setting]) this.#set(setting, before[name], true);
    // Also what is only the default: from now on other files of the app would look like those from before.
    this.#write();
  }

  get values(): Readonly<AppSettingValues> {
    return this.#values;
  }

  /** A server has told its settings once, so this computer was connected. */
  get met() {
    return this.#computer !== null;
  }

  /** The server does not know all that this app keeps there, so some of it stays only here. */
  get behind() {
    return this.#unknown || this.#refused.size > 0;
  }

  /** The server left it to the default, and nobody chose it here. */
  untouched(name: AppSettingName) {
    return this.#heard.has(name) && !this.#own.has(name) && isDeepStrictEqual(this.#values[name], DEFAULTS[name]);
  }

  /** The owner changed something here. */
  change<N extends AppSettingName>(name: N, value: AppSettingValues[N]) {
    if (isDeepStrictEqual(this.#values[name], value) && this.#own.has(name)) return;
    const before = this.#values;
    this.#set(name, value, true);
    this.#unsent.set(name, { request_id: randomUUID(), value });
    this.#write();
    this.#tell(before);
  }

  /** The server is there again, or another one is. */
  connected() {
    this.#refused.clear();
    return this.sync();
  }

  /** This computer asks to be connected, perhaps to another server. What it has is not from that one. */
  connects() {
    if (!this.ask) return;
    this.#connections++;
    this.#unknown = false;
    if (this.#due) return;
    this.#due = true;
    this.#write();
  }

  /** Before work begins: whether the settings of the server are here. A new app would otherwise work
   * by rules that its owner changed long ago. It asks until they come, `holds` ends or `most` is over.
   * Once they were here, work begins with them, whether the server answers or not. */
  async received({ holds = () => true, late = () => undefined, most = MOST, pause = PAUSE }: Waiting = {}): Promise<boolean> {
    const end = ticks.now() + most;
    const here = () => !this.#due || this.#unknown;
    for (let asked = 0; !here() && holds() && ticks.now() < end; asked++) {
      if (asked) {
        late();
        await sleep(Math.min(pause, end - ticks.now()));
      }
      const enough = new AbortController();
      await Promise.race([this.sync(), sleep(Math.max(0, end - ticks.now()), undefined, { signal: enough.signal }).catch(() => undefined)]);
      enough.abort();
    }
    return here();
  }

  /** Sends what the server does not have and takes what it says. Without an answer all stays. */
  sync(): Promise<void> {
    if (!this.ask) return Promise.resolve();
    this.#again = true;
    this.#asking ??= Promise.resolve()
      .then(async () => {
        while (this.#again) {
          this.#again = false;
          await this.#exchange();
        }
      })
      .finally(() => (this.#asking = undefined));
    return this.#asking;
  }

  async #exchange() {
    const connection = this.#connections;
    const sent = Object.fromEntries([...this.#unsent].filter(([name]) => !this.#refused.has(name)));
    let answer = await this.#send({ settings: sent });
    if (!answer) return;
    if (answer.computer !== this.#computer) {
      // This computer was connected for the first time or anew, and brings what it has.
      // What was changed since goes by itself, as it counts more than what the server has.
      const own = NAMES.filter((name) => this.#own.has(name) && !this.#unsent.has(name));
      const first = Object.fromEntries(own.map((name) => [name, { request_id: randomUUID(), value: this.#values[name] }]));
      if (own.length) {
        answer = await this.#send({ settings: first, first: true });
        if (!answer) return;
        Object.assign(sent, first);
      }
    }
    // What was asked before a new connection was answered by the server from before it.
    if (connection === this.#connections) this.#due = false;
    this.#take(answer, sent);
  }

  async #send(change: AppSettingsChange) {
    const path = '/settings';
    const answer = await this.ask!(Object.keys(change.settings).length ? { method: 'PUT', path, body: change as unknown as Fields } : { method: 'GET', path });
    const read = good(answer);
    if (read || answer.status === 404) this.#unknown = !read;
    return read;
  }

  #take({ computer, settings, refused = [] }: Answer, sent: Record<string, AppSettingWish>) {
    const before = this.#values;
    this.#computer = computer;
    for (const [name, wish] of Object.entries(sent)) {
      const now = this.#unsent.get(name);
      if (refused.includes(name)) {
        this.#refused.add(name);
        // It waits for a server that knows it, as the choice of the owner of this computer.
        if (!now) this.#unsent.set(name, wish);
      } else if (now?.request_id === wish.request_id) this.#unsent.delete(name);
    }
    for (const [name, held] of Object.entries(settings)) {
      this.#heard.add(name);
      // The server was renewed while this app was connected, and knows it now.
      if (!(name in sent) && this.#refused.delete(name)) this.#again = true;
      // The owner changed it once more while the answer was on its way.
      if (this.#unsent.has(name) || !isFields(held)) continue;
      if (!this.#set(name, held.value, held.from === 'computer') && name in APP_SETTINGS && !this.#complained.has(name)) {
        this.#complained.add(name);
        console.error(`The server has a value for ${name} that this version does not know. The one before it stays.`);
      }
    }
    this.#write();
    this.#tell(before);
  }

  /** Whether this version knows the setting and the value. */
  #set(name: string, value: unknown, own: boolean): boolean {
    const known = NAMES.find((one) => one === name);
    if (!known || !accepts(known, value)) return false;
    // The server writes the parts of a list in another order.
    if (!isDeepStrictEqual(this.#values[known], value)) this.#values = { ...this.#values, [known]: value };
    // Before anybody hears of the change, or it would be told in the language from before.
    if (known === 'language') speak(this.#values.language);
    if (own) this.#own.add(known);
    else this.#own.delete(known);
    return true;
  }

  #tell(before: AppSettingValues) {
    const names = NAMES.filter((name) => before[name] !== this.#values[name]);
    if (names.length) this.changed(names);
  }

  #written = '';
  #write() {
    if (!this.path) return;
    const next = {
      settings: Object.fromEntries(NAMES.map((name) => [name, { value: this.#values[name], own: this.#own.has(name) }])),
      unsent: Object.fromEntries(this.#unsent),
      computer: this.#computer,
      ...(this.#due ? { due: true } : {}),
    };
    const text = JSON.stringify(next);
    if (text === this.#written) return;
    this.#written = text;
    writeSmall(this.path, next);
  }
}
