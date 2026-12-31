// The work ended although the owner can do nothing about it: our server, the photo storage or the way to Instagram went away,
// the engine or the page broke down, or something could not be read. It goes on by itself, and only what stays strange for long
// is told to the owner as a problem. The rests of Instagram have nothing to do with it.
import type { Situation } from '../../../../../ui/src/words/words';
import type { HostState } from '../../host/base/types';
import { ticks } from '../../host/base/ticks';

export type Away = 'server_away' | 'network_away' | 'storage_away' | 'engine_again' | 'page_again' | 'disk_full' | 'turn' | 'again';
/**
 * What becomes of the work after each end. A new situation does not compile before somebody decided about it.
 * `owner`: only a person can go on, or decided it. `limit`: Instagram asked for a rest, which has its own rules.
 * `none`: it is no end of a run.
 */
const ENDS: Record<Situation, Away | 'owner' | 'limit' | 'none'> = {
  server_lost: 'server_away',
  network_away: 'network_away',
  storage_lost: 'storage_away',
  engine_ended: 'engine_again',
  page_ended: 'page_again',
  disk_full: 'disk_full',
  server_busy: 'turn',
  // Nobody knows why, or a page was slow. It costs a few pages to find out whether it passes.
  problem: 'again',
  server_disagrees: 'again',
  // The server is there, and says the same again soon. Until then no page is opened for nothing.
  server_unread: 'again',
  posts_unread: 'again',
  list_unread: 'again',
  not_understood: 'again',

  sign_in: 'owner',
  other_login: 'owner',
  check_screen: 'owner',
  page_language: 'owner',
  restricted: 'owner',
  profile_private: 'owner',
  profile_gone: 'owner',
  profile_replaced: 'owner',
  profile_off: 'owner',
  storage_off: 'owner',
  server_paused: 'owner',
  server_moved: 'owner',
  storage_unclear: 'owner',
  no_folder: 'owner',
  no_profiles: 'owner',
  server_settings: 'owner',
  list_limited: 'owner',
  saved_full: 'owner',
  server_too_old: 'owner',
  update_required: 'owner',
  files_unreadable: 'owner',
  connection_refused: 'owner',
  not_connected: 'owner',
  // The engine tried it with several posts already. Without it no photo can be kept.
  detector_broken: 'owner',
  // Not one post could be read. More tries would open more pages for nothing.
  page_changed: 'owner',
  // Two computers must not take the work from each other.
  taken_over: 'owner',
  other_computer: 'owner',
  unfinished_before: 'owner',
  paused: 'owner',
  stopped: 'owner',
  cancelled: 'owner',

  too_many_requests: 'limit',
  too_many_requests_open: 'limit',
  refused_elsewhere: 'limit',
  gave_up: 'limit',
  rate_limit_stopped: 'limit',
  pace: 'limit',
  pace_day: 'limit',
  pace_day_lowered: 'limit',
  hours: 'limit',
  rest: 'limit',

  network: 'none',
  server_away: 'none',
  database_away: 'none',
  server_starting: 'none',
  server_behind: 'none',
  storage_away: 'none',
  engine_again: 'none',
  engine_silent: 'none',
  page_again: 'none',
  again: 'none',
  turn: 'none',
  updating: 'none',
  own_run_ending: 'none',
  computer_not_answering: 'none',
  waiting_for_computer: 'none',
  saving: 'none',
  scheduled: 'none',
  no_caption_computer: 'none',
  captions_no_server: 'none',
  captions_not_started: 'none',
  captions_no_ollama: 'none',
  captions_no_model: 'none',
  captions_setup_failed: 'none',
  connection_code: 'none',
  connection_declined: 'none',
  connection_expired: 'none',
  connections_full: 'none',
};
const MINUTE = 60_000;
/** So often without one more finished post, and how long before each try. Most are asked for about half an hour. An engine or a
 * page that breaks down again and again at the same place is told soon, and pages that could not be read are left alone for longer. */
const TRIES: Record<Away, { most: number; first: number; longest: number }> = {
  server_away: { most: 11, first: 5_000, longest: 5 * MINUTE },
  network_away: { most: 11, first: 5_000, longest: 5 * MINUTE },
  storage_away: { most: 11, first: 5_000, longest: 5 * MINUTE },
  turn: { most: 11, first: 5_000, longest: 5 * MINUTE },
  engine_again: { most: 3, first: 5_000, longest: 5 * MINUTE },
  page_again: { most: 3, first: 5_000, longest: 5 * MINUTE },
  disk_full: { most: 3, first: 5_000, longest: 5 * MINUTE },
  again: { most: 3, first: 10 * MINUTE, longest: 40 * MINUTE },
};
const isAway = (end: string): end is Away => Object.hasOwn(TRIES, end);

/** What the collection has to wait for, if it ended only because of that. */
export function awayOf({ phase, situation }: HostState['run']): Away | undefined {
  // An end without any reason is the least known of all.
  const end = ENDS[situation ?? 'problem'];
  return ['failed', 'needs_attention'].includes(phase) && isAway(end) ? end : undefined;
}

const LOOK = 15_000;

export class Outage {
  /** How often it was tried in vain because of each. */
  #tries: Partial<Record<Away, number>> = {};
  #posts = -1;
  #due = 0;
  /** The work waits for this and goes on by itself. */
  away: Away | undefined;

  /** A collection ended this way, with so many finished posts. */
  begins(away: Away, posts: number, now = ticks.now()) {
    if (posts > this.#posts) [this.#posts, this.#tries] = [posts, {}];
    const tries = this.#tries[away] ?? 0;
    this.#tries[away] = tries + 1;
    const { most, first, longest } = TRIES[away];
    this.away = tries < most ? away : undefined;
    this.#due = now + Math.min(first * 2 ** tries, longest);
  }
  /** The work could not even begin again. */
  fails() {
    if (this.away) this.begins(this.away, this.#posts);
  }
  /** When it is tried again, where that takes so long that the owner wants to know. */
  tellsWhen(now = ticks.now()) {
    return this.away && this.#due - now > MINUTE ? ticks.shown(this.#due) : undefined;
  }
  due(now = ticks.now()) {
    return !!this.away && now >= this.#due;
  }
  /** There is still no way, so this was no try. */
  looksAgain(now = ticks.now()) {
    this.#due = now + LOOK;
  }
  /** The owner decided, so all starts anew. */
  forget() {
    this.ends();
    [this.#posts, this.#tries] = [-1, {}];
  }
  /** The work goes on. */
  ends() {
    this.away = undefined;
  }
}
