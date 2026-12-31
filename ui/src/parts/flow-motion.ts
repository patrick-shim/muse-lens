// Moves the photos of the pipeline. Where each one belongs comes from the program; how it gets there,
// and what is seen of the work on its way, is decided here. Everything is handed to the browser as a
// finished animation, so nothing is computed while it moves.
import { useLayoutEffect, useRef, type RefObject } from 'react';
import { STEP, lasts, passes, placeAfter, travel, wayOf, type Moves, type Point, type Way } from './journey';

export type Work = 'scan' | 'match';
export type Traveller = {
  id: string;
  /** The x of its middle where it belongs. */
  x: number;
  /** How it lies there. Left out where it leans with the ribbon. */
  turn?: number | undefined;
  /** The stage where it is, or that it has just passed. */
  stage: number;
  /** It never passes that one. */
  dropped: boolean;
  /** It was there before the screen was opened. */
  old: boolean;
};
export type Stream = {
  /** Changes with the size of the place. Everything is then simply where it belongs. */
  width: number;
  height: number;
  /** Where the stages are, and what is seen of the work there. */
  gates: readonly { x: number; work?: Work | undefined }[];
  /** Where photos join the ribbon. */
  joins: number;
  card: { width: number; height: number };
  y: (x: number) => number;
  lean: (x: number) => number;
  /** The speed of the stream, in pixels per second. */
  most: number;
};

/** Photos follow each other at this distance in time, but never wait for longer than that. */
const APART = 420;
const PATIENCE = 1_500;
/** How long a photo needs to lie down on a pile, in tokens.css `--settle`. */
const SETTLE = 700;
const TURN = 450;
const SWEEP = 620;
/** Work that lasts is shown so often, and then the lit stage says it alone, for as long as that takes. */
const SWEEPS = 5;
const LIT = 600_000;
const MARK = 900;
const FADE = 140;
/** The work begins when a photo is so many cards before the stage. */
const NEAR = 1.7;

const calm = () => document.documentElement.dataset['unseen'] !== undefined || matchMedia('(prefers-reduced-motion: reduce)').matches;
const smooth = (share: number) => {
  const t = Math.min(1, Math.max(0, share));
  return t * t * (3 - 2 * t);
};

type Shown = { at: Point; size: number };
/** Work at one stage: begun once, and over when the photo passes. */
type Working = { sweep?: Animation | undefined; lit?: Animation | undefined };

class Journey {
  #way: Way;
  #moves: Moves;
  #delay = 0;
  #moving: Animation | undefined;
  /** What was planned for later, and is planned anew when the photo is to go elsewhere. */
  #planned: Animation[] = [];
  #works = new Map<number, Working>();

  constructor(
    readonly card: HTMLElement,
    readonly gates: readonly HTMLElement[],
    private stream: Stream,
    private to: Traveller,
  ) {
    this.#way = wayOf({ from: { x: stream.joins, y: stream.y(stream.joins) }, size: 1, joins: stream.joins, y: stream.y, lean: stream.lean });
    this.#moves = { places: [to.x - stream.joins], speeds: [0] };
  }

  get wants() {
    return this.to;
  }
  get #now() {
    const time = this.#moving?.currentTime;
    return typeof time === 'number' ? Math.max(0, time - this.#delay) : lasts(this.#moves);
  }

  /** It comes out of `source`, after `delay`. */
  enter(source: Shown, delay: number) {
    const { joins, y, lean } = this.stream;
    this.#way = wayOf({ from: source.at, size: source.size, joins, y, lean });
    this.#moves = { places: [this.#way.from], speeds: [0] };
    this.#go(delay);
    this.card.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 260, delay, fill: 'backwards' });
  }

  follow(to: Traveller) {
    const moved = Math.abs(to.x - this.to.x) > 0.5 || to.turn !== this.to.turn;
    const further = to.stage !== this.to.stage;
    this.to = to;
    if (moved || further) this.#go(Math.max(0, this.#delay - this.#elapsed));
  }
  get #elapsed() {
    const time = this.#moving?.currentTime;
    return typeof time === 'number' ? time : Infinity;
  }

  /** The work that goes on where it stands. */
  stand() {
    if (this.to.turn === undefined && !this.to.dropped) this.#work(this.to.stage, 0, undefined);
  }

  #go(delay: number) {
    const { stream, to, card } = this;
    const { at, speed } = placeAfter(this.#moves, this.#now);
    const turned = this.#turn(this.#now);
    const [before, end] = [at, to.x - stream.joins];
    const moves = travel(before, speed, end, stream.most);
    const time = lasts(moves);
    const start = this.#way.pose(before).turn;
    const finish = to.turn ?? this.#way.pose(end).turn;
    const turns = moves.places.map((place, i) => {
      const lean = this.#way.pose(place).turn;
      return lean + (turned - start) * (1 - smooth((i * STEP) / TURN)) + (finish - this.#way.pose(end).turn) * smooth(1 - (time - i * STEP) / TURN);
    });
    this.#moves = moves;
    this.#turns = turns;
    this.#delay = delay;
    const frames = moves.places.map((place, i) => {
      const { x, y, size } = this.#way.pose(place);
      return {
        translate: `${(x - stream.card.width / 2).toFixed(2)}px ${(y - stream.card.height / 2).toFixed(2)}px`,
        rotate: `${turns[i]!.toFixed(2)}deg`,
        scale: size.toFixed(3),
      };
    });
    const old = this.#moving;
    if (frames.length > 1) {
      this.#moving = card.animate(frames, { duration: time, delay, fill: 'backwards' });
      // From this very moment, or it would stand still for one picture.
      this.#moving.startTime = document.timeline.currentTime;
    } else this.#moving = undefined;
    old?.cancel();
    // One that is left out begins to fall a little before it has quite come to rest.
    const there = to.dropped ? (passes(moves, end - 8) ?? time) : time;
    card.style.setProperty('--wait', `${Math.round(delay + there)}ms`);
    card.style.setProperty('--land', `${Math.round(Math.max(0, delay + time - SETTLE))}ms`);
    this.#plan(delay);
  }
  #turns: readonly number[] = [];
  #turn(time: number) {
    if (!this.#turns.length) return this.to.turn ?? this.#way.pose(this.#moves.places[0]!).turn;
    const step = Math.min(this.#turns.length - 1, time / STEP);
    const before = Math.floor(step);
    return this.#turns[before]! + ((this.#turns[before + 1] ?? this.#turns[before]!) - this.#turns[before]!) * (step - before);
  }

  /** What is seen at the stages that it still comes to. It never shows more than has really happened. */
  #plan(delay: number) {
    for (const planned of this.#planned) if (Number(planned.currentTime ?? 0) < Number(planned.effect?.getTiming().delay ?? 0)) planned.cancel();
    this.#planned = [];
    for (const [index, work] of this.#works) if (work.lit?.playState === 'idle') this.#works.delete(index);
    const { gates, joins, card } = this.stream;
    gates.forEach(({ x }, index) => {
      const place = x - joins;
      // It is not there yet, or behind that already.
      if (index > this.to.stage || this.#moves.places[0]! >= place) return;
      const passed = index < this.to.stage || x < this.to.x - 1 ? passes(this.#moves, place) : undefined;
      const through = passed === undefined ? undefined : delay + passed;
      const near = place - card.width * NEAR;
      const at = this.#moves.places[0]! >= near ? delay : delay + (passes(this.#moves, near) ?? 0);
      // One that falls out there is judged when it arrives.
      this.#work(index, at, through ?? (this.to.dropped ? delay + (passes(this.#moves, place - 8) ?? lasts(this.#moves)) : undefined));
      if (through === undefined) return;
      const mark = this.card.querySelector('.sui-flow-mark');
      if (mark)
        this.#planned.push(
          mark.animate([{ opacity: 0, scale: 0.3 }, { opacity: 1, scale: 1.15, offset: 0.22 }, { opacity: 1, scale: 1, offset: 0.36 }, { opacity: 1, scale: 1, offset: 0.78 }, { opacity: 0, scale: 1 }], { duration: MARK, delay: through, easing: 'ease-out' }),
        );
      const gate = this.gates[index];
      if (gate) this.#planned.push(gate.animate([{ scale: 1 }, { scale: 1.24, offset: 0.35 }, { scale: 1 }], { duration: 520, delay: through, easing: 'ease-in-out' }));
    });
  }

  /** From `at` on, until it is `through`, or as long as it may take. */
  #work(index: number, at: number, through: number | undefined) {
    let work = this.#works.get(index);
    if (work) {
      if (through === undefined) return;
      // It goes on already: now it is known when it ends.
      const { sweep, lit } = work;
      if (lit?.effect instanceof KeyframeEffect) {
        const duration = Math.max(FADE * 2, Number(lit.currentTime ?? 0) - Number(lit.effect.getTiming().delay ?? 0) + through);
        lit.effect.setKeyframes(light(duration));
        lit.effect.updateTiming({ duration });
      }
      if (sweep && sweep.playState !== 'finished') {
        const gone = Number(sweep.currentTime ?? 0) - Number(sweep.effect?.getTiming().delay ?? 0);
        sweep.effect?.updateTiming({ iterations: Math.max(1, Math.ceil(gone / SWEEP), Math.round((gone + through) / SWEEP)) });
      }
      return;
    }
    work = {};
    this.#works.set(index, work);
    const kind = this.stream.gates[index]?.work;
    const long = through === undefined ? undefined : Math.max(FADE * 2, through - at);
    const lamp = this.gates[index]?.querySelector('.sui-gate-lit');
    if (lamp) work.lit = this.#keep(lamp.animate(light(long ?? LIT), { duration: long ?? LIT, delay: at }));
    const element = kind && this.card.querySelector(PART[kind]);
    if (!element) return;
    const times = long === undefined ? SWEEPS : Math.max(1, Math.round(long / SWEEP));
    work.sweep = this.#keep(
      element.animate(kind === 'scan' ? SCAN : MATCH, { duration: long === undefined ? SWEEP : long / times, iterations: times, delay: at, direction: kind === 'scan' ? 'alternate' : 'normal' }),
    );
  }
  #keep(animation: Animation) {
    this.#planned.push(animation);
    return animation;
  }

  /** The photo is taken away: what was begun for it ends, and it fades where it is. */
  leave(ghosts: HTMLElement) {
    for (const { lit } of this.#works.values()) lit?.cancel();
    for (const planned of this.#planned) planned.cancel();
    const { hidden, dropped, pile } = this.card.dataset;
    if (hidden !== undefined || dropped !== undefined || pile !== undefined || calm()) return;
    const { x, y, size } = this.#way.pose(this.#left);
    const ghost = this.card.cloneNode(true) as HTMLElement;
    Object.assign(ghost.style, { translate: `${x - this.stream.card.width / 2}px ${y - this.stream.card.height / 2}px`, scale: String(size) });
    ghosts.append(ghost);
    void ghost.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 320, fill: 'forwards' }).finished.then(() => ghost.remove(), () => ghost.remove());
  }
  /** Where it was last. An element that is gone has no time any more. */
  #left = 0;
  look() {
    this.#left = placeAfter(this.#moves, this.#now).at;
  }
  end() {
    this.#moving?.cancel();
    for (const planned of this.#planned) planned.cancel();
    this.card.style.removeProperty('--wait');
    this.card.style.removeProperty('--land');
  }
}

const PART: Record<Work, string> = { scan: '.sui-flow-scan > i', match: '.sui-flow-match' };
/** A stage that is lit for so long. */
const light = (duration: number): Keyframe[] => [{ opacity: 0 }, { opacity: 1, offset: FADE / duration }, { opacity: 1, offset: 1 - FADE / duration }, { opacity: 0 }];
/** A band of light that goes down and up again. */
const SCAN: Keyframe[] = [
  { opacity: 0, translate: '0 -100%' },
  { opacity: 1, translate: '0 -60%', offset: 0.15 },
  { opacity: 1, translate: '0 130%', offset: 0.85 },
  { opacity: 0, translate: '0 170%' },
];
/** Another one like it is held beside it, and laid upon it. */
const MATCH: Keyframe[] = [
  { opacity: 0, translate: '0 0', rotate: '0deg' },
  { opacity: 1, translate: '34% -14%', rotate: '7deg', offset: 0.4 },
  { opacity: 1, translate: '34% -14%', rotate: '7deg', offset: 0.55 },
  { opacity: 0, translate: '0 0', rotate: '0deg' },
];

/**
 * Lets every card go where its photo belongs. `source` tells where a new one comes from, in the
 * pixels of `place`. The cards have `data-photo`, the stages `data-gate`.
 */
export function useFlowMotion(place: RefObject<HTMLElement | null>, ghosts: RefObject<HTMLElement | null>, stream: Stream, travellers: readonly Traveller[], source: () => Shown) {
  const journeys = useRef(new Map<string, Journey>());
  const size = useRef('');
  const free = useRef(0);
  useLayoutEffect(() => {
    const root = place.current!;
    const all = journeys.current;
    const cards = new Map([...root.querySelectorAll<HTMLElement>('[data-photo]')].map((card) => [card.dataset['photo']!, card]));
    const gates = [...root.querySelectorAll<HTMLElement>('[data-gate]')];
    const room = `${stream.width} ${stream.height}`;
    // A narrow or low place has no ribbon, only its numbers.
    const quiet = calm() || !root.querySelector('.sui-ribbon')?.checkVisibility();
    const anew = size.current !== room || quiet;
    size.current = room;
    if (anew) {
      for (const journey of all.values()) journey.end();
      all.clear();
    }
    for (const [id, journey] of all)
      if (cards.get(id) !== journey.card) {
        if (ghosts.current) journey.leave(ghosts.current);
        all.delete(id);
      }
    if (quiet) return;
    const now = performance.now();
    // The oldest goes first.
    for (const to of [...travellers].reverse()) {
      const card = cards.get(to.id);
      if (!card) continue;
      const known = all.get(to.id);
      if (known) {
        known.follow(to);
        continue;
      }
      const journey = new Journey(card, gates, stream, to);
      all.set(to.id, journey);
      if (to.old || anew) journey.stand();
      else {
        const at = Math.max(now, Math.min(free.current, now + PATIENCE));
        free.current = at + APART;
        journey.enter(source(), at - now);
      }
    }
  });
  // Before React takes a card away, while its time still runs.
  for (const journey of journeys.current.values()) journey.look();
}
