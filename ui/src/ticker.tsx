// A band of lamps with words that run through it, as on the signs of a station.
//
// The words are drawn once with one pixel for each lamp. The page makes the lamps out of it:
// it enlarges the picture and lays a grid over it that stands still. So a new value costs one
// small drawing, and the motion costs none: it moves the finished picture from lamp to lamp.
import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore } from 'react';

export type TickerTone = 'ok' | 'warn' | 'hot' | 'accent';
export type TickerItem = {
  id: string;
  label: string;
  parts: readonly { word?: string; value: string; /** Keeps this much room, so nothing jumps when the value grows. */ widest?: string }[];
  /** From 0 to 1, drawn as a small bar. */
  share?: number;
  tone: TickerTone;
};

/** Pixels of the page for each lamp. */
const LAMP = 2;
const ROWS = 13;
/** Lamps each second. */
const PACE = 28;
/** How long a part stands when nothing may move. */
const STAND = 6_000;
const GAP = 7;
const BAR = { parts: 10, wide: 2, high: 6 };
const COLORS: Record<TickerTone | 'label' | 'off', string> = {
  label: '#b9c0ff',
  off: '#30356a',
  ok: '#57f5a4',
  warn: '#ffc44d',
  hot: '#ff6076',
  accent: '#ff8fd0',
};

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

/** Draws one item, or only measures it, and tells how many lamps wide it is. */
function put(pen: CanvasRenderingContext2D, item: TickerItem, left: number, draw: boolean) {
  let at = left;
  const say = (words: string, color: string, widest = words) => {
    const room = Math.ceil(Math.max(pen.measureText(words).width, pen.measureText(widest).width));
    pen.fillStyle = color;
    if (draw) pen.fillText(words, at, ROWS / 2 + 0.25);
    at += room;
  };
  say(item.label, COLORS.label);
  if (item.share !== undefined) {
    at += 4;
    const lit = Math.max(1, Math.round(item.share * BAR.parts));
    for (let part = 0; part < BAR.parts; part++, at += BAR.wide + 1) {
      pen.fillStyle = part < lit ? COLORS[item.tone] : COLORS.off;
      if (draw) pen.fillRect(at, (ROWS - BAR.high) >> 1, BAR.wide, BAR.high);
    }
  }
  item.parts.forEach(({ word, value, widest }, index) => {
    at += index ? GAP : 5;
    if (word) {
      say(word, COLORS.label);
      at += 4;
    }
    say(value, COLORS[item.tone], widest);
  });
  at += 11;
  pen.fillStyle = COLORS.off;
  if (draw) pen.fillRect(at, ROWS / 2 - 1, 3, 3);
  return at + 14 - left;
}

export function Ticker({ label, items }: { label: string; items: readonly TickerItem[] }) {
  const band = useRef<HTMLDivElement>(null);
  const sign = useRef<HTMLCanvasElement>(null);
  /** The room between two rounds of the words, as it is on the page now. */
  const round = useRef(0);
  const [lamps, setLamps] = useState(0);
  const [fonts, setFonts] = useState(0);
  const [page, setPage] = useState(0);
  const still = useCalm();
  const words = JSON.stringify(items);

  useEffect(() => {
    const watch = new ResizeObserver(([entry]) => setLamps(Math.ceil(entry!.contentRect.width / LAMP)));
    watch.observe(band.current!);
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
    const pen = canvas.getContext('2d', { willReadFrequently: true });
    if (!pen || !lamps) return;
    const font = `700 11.5px ${getComputedStyle(canvas).fontFamily}`;
    const ready = () => {
      pen.font = font;
      pen.textBaseline = 'middle';
    };
    ready();
    const all = JSON.parse(words) as TickerItem[];
    const widths = all.map((item) => put(pen, item, 0, false));
    let shown = all.map((item, index) => ({ item, wide: widths[index]! }));
    if (still) {
      // As many as fit side by side, then the next ones.
      const pages: (typeof shown)[] = [];
      let used = Infinity;
      for (const one of shown) {
        if (used + one.wide > lamps) pages.push([]), (used = GAP);
        pages.at(-1)!.push(one);
        used += one.wide;
      }
      shown = pages[page % pages.length] ?? [];
    }
    const long = shown.reduce((sum, { wide }) => sum + wide, 0);
    canvas.width = still ? lamps : lamps + long;
    canvas.height = ROWS;
    canvas.style.width = `${canvas.width * LAMP}px`;
    ready();
    let at = still ? GAP : 0;
    do for (const { item } of shown) at += put(pen, item, at, true);
    while (!still && long && at < canvas.width);
    // A lamp is on or off, with little between: thin strokes stay readable that way.
    const picture = pen.getImageData(0, 0, canvas.width, ROWS);
    for (let lamp = 3; lamp < picture.data.length; lamp += 4) picture.data[lamp] = Math.min(255, Math.max(0, (picture.data[lamp]! - 50) * 2));
    pen.putImageData(picture, 0, 0);
    if (round.current === long) return;
    // Another length: the words go on from where they are.
    const motion = canvas.getAnimations()[0];
    const passed = motion && round.current ? Number(motion.currentTime ?? 0) % ((round.current / PACE) * 1000) : 0;
    round.current = long;
    canvas.style.setProperty('--round', `${-long * LAMP}px`);
    canvas.style.setProperty('--lamps', String(long));
    canvas.style.setProperty('--time', `${long / PACE}s`);
    if (motion) motion.currentTime = passed % ((long / PACE) * 1000);
  }, [words, lamps, fonts, still, page]);

  return (
    <div className="sui-ticker" ref={band} role="img" aria-label={`${label}: ${tickerWords(items)}`}>
      <canvas ref={sign} aria-hidden />
    </div>
  );
}
