// What this app itself keeps and no other computer needs. Its settings are in `app-settings.ts`.
import { isSituation, type Situation } from '../../../../../ui/src/words/words';
import { UNREAD } from '../../../../../ui/src/words/situations';
import type { Missed, UnreadFile } from '../../shared/view';
import { isFields, readSmall, writeSmall, type Unreadable } from './small-file';

export type OwnState = {
  /** Work was going on when the app was last seen, and the owner had not stopped it. */
  working: boolean;
  /** The app runs. Still there at its next start, nobody had closed it: it broke down, or the power went. */
  open?: true | undefined;
  /** All profiles were asked for, and the stopped work of some goes on first. */
  everybody?: true | undefined;
  /** The profiles that were chosen to be collected from in turn, and those of them that are not done. */
  chosen?: { names: string[]; left: string[]; /** The server drew it: one visit, and then the server says who comes next. */ visit?: true | undefined } | undefined;
  /** Whether this computer collects from what the server draws, the turn it is at, since when that stands still, and how often
   * it ended without the server knowing. `begins`: its visit has yet to begin, whatever came in between. Nothing before the
   * server drew for the first time. */
  rota?: { on: boolean; turn?: number | undefined; /** Whose turn that is. */ name?: string | undefined; still?: number | undefined; ends?: number | undefined; begins?: true | undefined } | undefined;
  /** The turn that goes on of a set that this computer has for itself: of which set, which one, and since when nothing happens in it. */
  turn?: { set: number; due: string; still?: number } | undefined;
  /** Turns, named by their set and day, that do not begin again before `next`. */
  rests?: { turn: string; next: number }[] | undefined;
  /** The owner paused. No turn of a set begins until the owner has something collected again. */
  paused?: true | undefined;
  /** Whom the last collection of all could not collect from. */
  missed?: Missed[] | undefined;
  /** Photos that the profiles saved that had their turn before the present one. */
  saved?: number | undefined;
  /** Names of the caption computers by their address. */
  names: Record<string, string>;
  /** Whether the system was last told to start the app with the computer. What its owner changed there since stays. */
  atLogin?: boolean;
  /** Why asking to be connected came to nothing, until this computer asks again. */
  unconnected?: Situation | undefined;
  /** What the server calls this computer. It is proposed when it asks to be connected again. */
  called?: string | undefined;
  /** The owner disconnected this computer here, so that the server refuses it is no fault. */
  left?: true | undefined;
  /** The update that this computer was asked for from elsewhere. The app may end before it can tell so. */
  updating?: string | undefined;
  /** The owner was told once that the app goes on without its window. */
  toldAboutClose?: true;
  /** Files that could not be read, until the owner has seen it. */
  unread?: UnreadFile[] | undefined;
};

const isNames = (value: unknown): value is string[] => Array.isArray(value) && value.every((one) => typeof one === 'string');
const isChosen = (value: unknown): value is { names: string[]; left: string[] } => isFields(value) && isNames(value.names) && isNames(value.left);
/** There was one set before, and `begun` told that its turn went on. */
const isTurn = (value: unknown): value is { set?: unknown; due: string; still?: unknown } => isFields(value) && typeof value.due === 'string' && (typeof value.set === 'number' || value.begun === true);
const isRest = (value: unknown): value is { turn: string; next: number } => isFields(value) && typeof value.turn === 'string' && typeof value.next === 'number';
const isRota = (value: unknown): value is { on: boolean; turn?: unknown; name?: unknown; still?: unknown; ends?: unknown; begins?: unknown } => isFields(value) && typeof value.on === 'boolean';
const numbers = (of: Record<string, unknown>, names: readonly string[]) => Object.fromEntries(names.filter((name) => typeof of[name] === 'number').map((name) => [name, of[name]]));
const isMissed = (value: unknown): value is Missed => isFields(value) && typeof value.name === 'string' && isSituation(value.situation);
const isUnread = (value: unknown): value is UnreadFile =>
  isFields(value) && typeof value.name === 'string' && Object.hasOwn(UNREAD, value.name) && typeof value.at === 'number' && ['string', 'undefined'].includes(typeof value.aside);

export class Own {
  #now: OwnState;
  /** The app ended the last time without being closed. */
  readonly cutOff: boolean;

  /** Without a path nothing outlives the app. */
  constructor(
    readonly path?: string,
    unreadable?: Unreadable,
  ) {
    const kept = path ? readSmall(path, unreadable) : {};
    this.cutOff = kept.open === true;
    const visited = isFields(kept.chosen) && kept.chosen.visit === true;
    this.#now = {
      working: kept.working === true,
      ...(kept.everybody === true ? { everybody: true as const } : {}),
      // Of a turn that goes on, also that all of them were done: else it looks like one that the owner stopped.
      ...(isChosen(kept.chosen) && (kept.chosen.left.length || isTurn(kept.turn) || visited) ? { chosen: { names: kept.chosen.names, left: kept.chosen.left, ...(visited ? { visit: true as const } : {}) } } : {}),
      ...(isRota(kept.rota) ? { rota: { on: kept.rota.on, ...numbers(kept.rota, ['turn', 'still', 'ends']), ...(typeof kept.rota.name === 'string' ? { name: kept.rota.name } : {}), ...(kept.rota.begins === true ? { begins: true as const } : {}) } } : {}),
      ...(Array.isArray(kept.missed) && kept.missed.some(isMissed) ? { missed: kept.missed.filter(isMissed) } : {}),
      ...(typeof kept.saved === 'number' && kept.saved > 0 ? { saved: kept.saved } : {}),
      ...(isTurn(kept.turn) ? { turn: { set: typeof kept.turn.set === 'number' ? kept.turn.set : 1, due: kept.turn.due, ...(typeof kept.turn.still === 'number' ? { still: kept.turn.still } : {}) } } : {}),
      ...(Array.isArray(kept.rests) && kept.rests.some(isRest) ? { rests: kept.rests.filter(isRest) } : {}),
      ...(kept.paused === true ? { paused: true as const } : {}),
      names: isFields(kept.names) ? Object.fromEntries(Object.entries(kept.names).filter((entry): entry is [string, string] => typeof entry[1] === 'string')) : {},
      ...(typeof kept.atLogin === 'boolean' ? { atLogin: kept.atLogin } : {}),
      ...(typeof kept.unconnected === 'string' && isSituation(kept.unconnected) ? { unconnected: kept.unconnected } : {}),
      ...(typeof kept.called === 'string' && kept.called ? { called: kept.called } : {}),
      ...(kept.left === true ? { left: true as const } : {}),
      ...(typeof kept.updating === 'string' ? { updating: kept.updating } : {}),
      ...(kept.toldAboutClose === true ? { toldAboutClose: true as const } : {}),
      ...(Array.isArray(kept.unread) && kept.unread.some(isUnread) ? { unread: kept.unread.filter(isUnread) } : {}),
    };
  }
  get state(): Readonly<OwnState> {
    return this.#now;
  }
  change(patch: Partial<OwnState>) {
    const next = { ...this.#now, ...patch };
    if (JSON.stringify(next) === JSON.stringify(this.#now)) return;
    this.#now = next;
    if (this.path) writeSmall(this.path, next);
  }
  opened() {
    this.change({ open: true });
  }
  closed() {
    this.change({ open: undefined });
  }
  /** The newest of each file is what counts for the owner. The log has all of them. */
  unreadable(files: readonly UnreadFile[]) {
    if (!files.length) return;
    const kind = ({ name }: UnreadFile) => name.replace(/_(before|lost)$/, '');
    const before = (this.#now.unread ?? []).filter((file) => !files.some((one) => kind(one) === kind(file)));
    this.change({ unread: [...before, ...files] });
  }
  name(address: string, name: string) {
    const { [address]: _, ...others } = this.#now.names;
    this.change({ names: name ? { ...others, [address]: name } : others });
  }
}
