// How a photo travels along the ribbon: where it is and how fast at every moment, as numbers. Pure.
// What the program tells comes in jerks: three stages may end within a tenth of a second, or one
// lasts for ten. A photo follows that like something that floats. It keeps its speed when it hears
// of a new place, never goes faster than the stream, and comes to rest slowly.

export type Point = { x: number; y: number };
/** Its middle, how it leans and how large it is. */
export type Pose = Point & { turn: number; size: number };

/** A way that begins at `from`, outside of the ribbon, and joins it at `joins`. Places on it are lengths: below zero before it joins. */
export type Way = { from: number; pose: (at: number) => Pose };

/** Per second: how eagerly it follows. Lower is calmer, and further behind the news. */
const PULL = 2.3;
/** It takes on so many times its highest speed within a second. */
const GENTLE = 2.2;
/** How fast it goes at least until it is there, so it does not creep over the last pixels. */
const LAST = 36;
/** The time between two poses. Between them it goes straight. */
export const STEP = 1000 / 30;
const FINER = 8;
/** Longer than any way takes. */
const MOST = 12_000;

export type Moves = {
  /** The place at every STEP of time. */
  places: readonly number[];
  speeds: readonly number[];
};

/** From `at`, with `speed` per second, to `to`. It is never faster than `most`, or than it was. */
export function travel(at: number, speed: number, to: number, most: number): Moves {
  const places = [at];
  const speeds = [speed];
  const time = STEP / FINER / 1000;
  while (Math.abs(to - at) > 0.01 && places.length * STEP < MOST) {
    for (let i = 0; i < FINER; i++) {
      const way = Math.sign(to - at);
      const push = PULL * PULL * (to - at) - 2 * PULL * speed;
      // It slows down as it needs to, but a far way must not throw it off.
      speed += (push * way > 0 ? Math.min(push * way, most * GENTLE) * way : push) * time;
      speed = Math.max(-most, Math.min(most, speed));
      const near = Math.abs(to - at) < LAST;
      if (near && speed * way < LAST) speed = Math.max(speed * way, LAST * 0.5) * way;
      const next = at + speed * time;
      // It is there, or would pass the place.
      if (near && (to - next) * way <= 0) {
        at = to;
        speed = 0;
        break;
      }
      at = next;
    }
    places.push(at);
    speeds.push(speed);
  }
  if (at !== to) {
    places.push(to);
    speeds.push(0);
  }
  return { places, speeds };
}

/** Where it is after so many milliseconds. */
export function placeAfter({ places, speeds }: Moves, time: number): { at: number; speed: number } {
  const step = Math.min(places.length - 1, Math.max(0, time / STEP));
  const before = Math.floor(step);
  const share = step - before;
  const between = (values: readonly number[]) => values[before]! + ((values[before + 1] ?? values[before]!) - values[before]!) * share;
  return { at: between(places), speed: between(speeds) };
}

/** When it passes `place`, in milliseconds. Nothing when it does not. */
export function passes({ places }: Moves, place: number): number | undefined {
  const index = places.findIndex((at, i) => i > 0 && places[i - 1]! < place && at >= place);
  if (index < 0) return undefined;
  const before = places[index - 1]!;
  return (index - 1 + (place - before) / (places[index]! - before)) * STEP;
}

export const lasts = ({ places }: Moves) => (places.length - 1) * STEP;

/** Pieces of the way before the ribbon, to know its length. */
const PIECES = 48;

/**
 * The ribbon `y(x)`, which a photo joins at `joins`. It comes from `from`, where it is `size` times as
 * large, in a bow that ends in the direction of the ribbon. `lean` is how a photo stands at an x.
 */
export function wayOf({ from, size, joins, y, lean }: { from: Point; size: number; joins: number; y: (x: number) => number; lean: (x: number) => number }): Way {
  const end = { x: joins, y: y(joins) };
  const slope = (y(joins + 1) - end.y) / 1;
  const reach = Math.max(60, Math.hypot(end.x - from.x, end.y - from.y) * 0.5);
  // Up from the page first, then into the ribbon from behind.
  const first = { x: from.x - reach * 0.45, y: from.y - reach * 0.7 };
  const second = { x: end.x - reach, y: end.y - slope * reach };
  const bow = (t: number): Point => {
    const [a, b, c, d] = [(1 - t) ** 3, 3 * (1 - t) ** 2 * t, 3 * (1 - t) * t * t, t ** 3];
    return { x: a * from.x + b * first.x + c * second.x + d * end.x, y: a * from.y + b * first.y + c * second.y + d * end.y };
  };
  const points = Array.from({ length: PIECES + 1 }, (_, i) => bow(i / PIECES));
  const lengths = [0];
  for (let i = 1; i <= PIECES; i++) lengths.push(lengths[i - 1]! + Math.hypot(points[i]!.x - points[i - 1]!.x, points[i]!.y - points[i - 1]!.y));
  const length = lengths[PIECES]!;
  const pose = (at: number): Pose => {
    if (at >= 0) return { x: joins + at, y: y(joins + at), turn: lean(joins + at), size: 1 };
    const gone = Math.max(0, length + at);
    const index = Math.max(1, lengths.findIndex((to) => to >= gone));
    const share = (gone - lengths[index - 1]!) / (lengths[index]! - lengths[index - 1]! || 1);
    const [before, after] = [points[index - 1]!, points[index]!];
    // It is small when it reaches the ribbon, and stays so.
    const done = Math.min(1, gone / length / 0.85);
    const eased = done * done * (3 - 2 * done);
    return { x: before.x + (after.x - before.x) * share, y: before.y + (after.y - before.y) * share, turn: lean(joins) * eased, size: size + (1 - size) * eased };
  };
  return { from: -length, pose };
}
