// A thin band of readings below the menu, as in the cluster of a car. Numbers are digits of
// seven segments, and the segments that are off stay faintly there. Words are ordinary type.
//
// All of it is drawn once, one pixel of the drawing for one pixel of the screen, and runs by
// whole pixels of the screen at one pace. So it is as sharp in motion as at rest, a new value
// draws only its own item again, and the motion draws nothing.
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';

/** One color for all, and another only for what is high or waits. */
export type TickerTone = 'ok' | 'warn' | 'hot';
export type TickerItem = {
  id: string;
  label: string;
  /** The label is a name, which gets the colors of names. */
  named?: boolean;
  parts: readonly { word?: string; value: string; /** Keeps this much room, so nothing jumps when the value grows. */ widest?: string }[];
  /** From 0 to 1, drawn as a small bar. */
  share?: number;
  tone: TickerTone;
};

/** Pixels of the page each second. */
const PACE = 30;
/** How long a part stands when nothing may move. */
const STAND = 6_000;
const HEIGHT = 20;
const BARS = 12;
/** Its colors are `--sign-…` in tokens.css. Those of a name are a run, as in `--name`. */
type Colors = Record<'ok' | 'warn' | 'hot' | 'label' | 'off' | 'line', string> & { name: string[] };
function colorsOf(style: CSSStyleDeclaration): Colors {
  const of = (name: string) => style.getPropertyValue(`--sign-${name}`).trim();
  return { ok: of('ok'), warn: of('warn'), hot: of('hot'), label: of('label'), off: of('off'), line: of('line'), name: [of('name-1'), of('name-2'), of('name-3')] };
}

const calm = () => matchMedia('(prefers-reduced-motion: reduce)');
const useCalm = () =>
  useSyncExternalStore(
    (changed) => {
      const query = calm();
      query.addEventListener('change', changed);
      return () => query.removeEventListener('change', changed);
    },
    () => calm().matches,
    () => true,
  );

/** What it says, for those who hear the page. */
export const tickerWords = (items: readonly TickerItem[]) =>
  items.map(({ label, parts }) => `${label} ${parts.map(({ word, value }) => (word ? `${word} ${value}` : value)).join(', ')}`).join('. ');

/** Which segments each digit lights: top, upper right, lower right, bottom, lower left, upper left, middle. */
const LIT = [0b0111111, 0b0000110, 0b1011011, 0b1001111, 0b1100110, 0b1101101, 0b1111101, 0b0000111, 0b1111111, 0b1101111];

/** Draws in whole pixels of the screen, of which `ratio` are one pixel of the page. */
class Dial {
  readonly #thick: number;
  readonly #wide: number;
  readonly #high: number;
  readonly #top: number;
  readonly #gap: number;
  /** Where the next thing goes. */
  at = 0;

  constructor(
    readonly pen: CanvasRenderingContext2D,
    readonly ratio: number,
    readonly family: string,
    readonly colors: Colors,
  ) {
    this.#thick = Math.max(1, Math.round(1.4 * ratio));
    this.#wide = Math.round(6 * ratio);
    // Both halves of a digit are alike.
    this.#high = 2 * Math.round(5 * ratio - this.#thick / 2) + this.#thick;
    this.#top = Math.round((HEIGHT * ratio - this.#high) / 2);
    this.#gap = this.#thick + 2 * Math.max(1, Math.round(ratio));
  }

  skip(room: number) {
    this.at += Math.round(room * this.ratio);
  }

  name(name: string) {
    this.pen.font = `700 ${12 * this.ratio}px ${this.family}`;
    const run = this.pen.createLinearGradient(this.at, 0, this.at + this.pen.measureText(name).width, 0);
    this.colors.name.forEach((color, index, all) => run.addColorStop(index / (all.length - 1), color));
    this.words(name, run, 12, 700);
  }

  words(words: string, color: string | CanvasGradient, size: number, weight: number) {
    this.pen.font = `${weight} ${size * this.ratio}px ${this.family}`;
    this.pen.fillStyle = color;
    this.pen.fillText(words, this.at, this.#top + this.#high - Math.round(0.5 * this.ratio));
    this.at += Math.ceil(this.pen.measureText(words).width);
  }

  /** The digits of `number`, with `cells` places at least. */
  number(number: string, color: string, cells = 0) {
    const { pen } = this;
    for (let empty = number.replace(/\D/g, '').length; empty < cells; empty++) this.#digit(0, color);
    for (const sign of number) {
      pen.fillStyle = color;
      if (sign === ':') {
        for (const part of [0.3, 0.7]) pen.fillRect(this.at, this.#top + Math.round(this.#high * part - this.#thick / 2), this.#thick, this.#thick);
        this.at += this.#thick + this.#gap;
      } else if (sign === '.' || sign === ',') {
        // Between two digits there is room for it already.
        const tail = sign === ',' ? this.#thick : 0;
        pen.fillRect(this.at - this.#gap + ((this.#gap - this.#thick) >> 1), this.#top + this.#high - this.#thick, this.#thick, this.#thick + tail);
      } else this.#digit(LIT[Number(sign)]!, color);
    }
    this.at -= this.#gap;
  }

  #digit(lit: number, color: string) {
    const [t, w, h, half] = [this.#thick, this.#wide, this.#high, (this.#high - this.#thick) / 2];
    // The corners belong to the upright segments, cut a little.
    const across = (y: number) => [t, y, w - 2 * t, t] as const;
    const upright = (x: number, y: number) => [x, y, t, half - 1] as const;
    [across(0), upright(w - t, 1), upright(w - t, half + 1), across(h - t), upright(0, half + 1), upright(0, 1), across(half)].forEach(([x, y, wide, high], segment) => {
      this.pen.fillStyle = (lit >> segment) & 1 ? color : this.colors.off;
      this.pen.fillRect(this.at + x, this.#top + y, wide, high);
    });
    this.at += w + this.#gap;
  }

  bars(share: number, color: string) {
    const lit = Math.max(1, Math.round(share * BARS));
    for (let bar = 0; bar < BARS; bar++, this.at += 2 * this.#thick) {
      this.pen.fillStyle = bar < lit ? color : this.colors.off;
      this.pen.fillRect(this.at, this.#top, this.#thick, this.#high);
    }
    this.at -= this.#thick;
  }

  line() {
    this.pen.fillStyle = this.colors.line;
    this.pen.fillRect(this.at, this.#top, Math.max(1, Math.floor(this.ratio)), this.#high);
  }

  /** Numbers in digits, and what is around them in words. */
  value(value: string, color: string, widest?: string) {
    const pieces = value.split(/(\d[\d.,:]*\d|\d)/).filter(Boolean);
    const counted = pieces.length > 1 || /^\d/.test(value);
    const cells = widest?.match(/\d/g)?.length;
    pieces.forEach((piece, index) => {
      if (/^\d/.test(piece)) {
        if (index) this.skip(2);
        this.number(piece, color, index ? 0 : cells);
        return;
      }
      if (index) this.skip(2.5);
      if (counted && piece.length < 6) this.words(piece.trim(), this.colors.label, 10, 500);
      else this.words(piece.trim(), color, 11.5, 600);
    });
  }

  item({ label, named, parts, share, tone }: TickerItem) {
    if (named) this.name(label);
    else this.words(label, this.colors.label, 11.5, 500);
    if (share !== undefined) {
      this.skip(7);
      this.bars(share, this.colors[tone]);
    }
    parts.forEach(({ word, value, widest }, index) => {
      this.skip(index ? 10 : 7);
      if (word) {
        this.words(word, this.colors.label, 11.5, 500);
        this.skip(5);
      }
      const from = this.at;
      this.value(value, this.colors[tone], widest);
      if (widest) this.at = Math.max(this.at, from + this.#room(widest));
    });
    this.skip(16);
    this.line();
    this.skip(16);
  }

  /** How wide a value is, drawn where nobody sees it. */
  #room(value: string) {
    const from = this.at;
    this.at = -100_000;
    this.value(value, this.colors.off);
    const room = this.at + 100_000;
    this.at = from;
    return room;
  }

  /** How wide an item is. */
  measure(item: TickerItem) {
    this.at = -100_000;
    this.item(item);
    return this.at + 100_000;
  }
}

type Drawn = { of: string; items: TickerItem[]; rooms: number[]; long: number };

export function Ticker({ label, items }: { label: string; items: readonly TickerItem[] }) {
  const band = useRef<HTMLDivElement>(null);
  const sign = useRef<HTMLCanvasElement>(null);
  /** What the drawing shows now. */
  const drawn = useRef<Drawn>(undefined);
  /** The width of the band in pixels of the screen. */
  const [wide, setWide] = useState(0);
  const [fonts, setFonts] = useState(0);
  const [page, setPage] = useState(0);
  const still = useCalm();
  const words = JSON.stringify(items);

  useEffect(() => {
    // It also tells when the window comes to a screen with other pixels.
    const watch = new ResizeObserver(([entry]) => setWide(Math.round(entry!.contentRect.width * devicePixelRatio)));
    watch.observe(band.current!, { box: 'device-pixel-content-box' });
    void document.fonts.ready.then(() => setFonts(1));
    return () => watch.disconnect();
  }, []);
  useEffect(() => {
    if (!still) return;
    const timer = setInterval(() => document.documentElement.hasAttribute('data-unseen') || setPage((now) => now + 1), STAND);
    return () => clearInterval(timer);
  }, [still]);

  useLayoutEffect(() => {
    const canvas = sign.current!;
    const pen = canvas.getContext('2d');
    if (!pen || !wide) return;
    const ratio = devicePixelRatio;
    const style = getComputedStyle(canvas);
    const dial = new Dial(pen, ratio, style.fontFamily, colorsOf(style));
    const edge = Math.round(14 * ratio);
    let shown = (JSON.parse(words) as TickerItem[]).map((item) => ({ item, room: dial.measure(item) }));
    if (still) {
      // As many as fit side by side, then the next ones.
      const pages: (typeof shown)[] = [];
      let used = Infinity;
      for (const one of shown) {
        if (used + one.room > wide) pages.push([]), (used = edge);
        pages.at(-1)!.push(one);
        used += one.room;
      }
      shown = pages[page % pages.length] ?? [];
    }
    const rooms = shown.map(({ room }) => room);
    const long = rooms.reduce((sum, room) => sum + room, 0);
    const before = drawn.current;
    const now: Drawn = { of: JSON.stringify([wide, ratio, fonts, still, shown.map(({ item, room }) => [item.id, room])]), items: shown.map(({ item }) => item), rooms, long };
    drawn.current = now;
    const same = before?.of === now.of;
    if (!same) {
      canvas.width = still ? wide : wide + long;
      canvas.height = Math.round(HEIGHT * ratio);
      canvas.style.width = `${canvas.width / ratio}px`;
      canvas.style.height = `${canvas.height / ratio}px`;
    }
    let at = still ? edge : 0;
    do
      now.items.forEach((item, index) => {
        const room = rooms[index]!;
        if (!same || JSON.stringify(before.items[index]) !== JSON.stringify(item)) {
          if (same) pen.clearRect(at, 0, room, canvas.height);
          dial.at = at;
          dial.item(item);
        }
        at += room;
      });
    while (!still && long && at < canvas.width);
    if (still || !long || before?.long === long) return;
    const motion = canvas.getAnimations()[0];
    const time = (length: number) => (length / ratio / PACE) * 1000;
    // Another length: what stands at the left end stays there, however wide the others are now.
    let [first, inside] = [0, motion && before?.long ? (Number(motion.currentTime ?? 0) % time(before.long)) / time(1) : 0];
    while (before && first < before.rooms.length - 1 && inside >= before.rooms[first]!) inside -= before.rooms[first++]!;
    const from = Math.max(0, now.items.findIndex(({ id }) => id === before?.items[first]?.id));
    const begin = rooms.slice(0, from).reduce((sum, room) => sum + room, 0) + Math.min(inside, rooms[from]!);
    canvas.style.setProperty('--round', `${-long / ratio}px`);
    canvas.style.setProperty('--steps', String(long));
    canvas.style.setProperty('--time', `${time(long)}ms`);
    if (motion) motion.currentTime = time(begin);
  }, [words, wide, fonts, still, page]);

  return (
    <div className="sui-ticker" ref={band} role="img" aria-label={`${label}: ${tickerWords(items)}`}>
      <canvas ref={sign} aria-hidden />
    </div>
  );
}
