import { useEffect, useId, useRef, useState, type CSSProperties } from 'react';
import { count } from './format';
import { Icon, type IconName } from './icons';

export type Stage = {
  id: string;
  label: string;
  icon: IconName;
  /** Left out while it is not known. */
  count?: number | undefined;
  /** Photos that wait for this stage. */
  left?: number | undefined;
};

export type FlowPhoto = {
  id: string;
  /** Without a picture an empty card moves, so the work is still seen. */
  src?: string | undefined;
  /** The stage the photo is at now. */
  stage: string;
  /** That stage is behind it, and it waits for the next one. After the last it lies on the pile. */
  passed?: boolean;
  /** It was left out at this stage. */
  dropped?: boolean;
  /** Its caption is being written. */
  writing?: boolean;
};

/** Photos that were left out at `stage`. */
export type Drop = { label: string; count: number; detail: string; stage: string };

/** All lengths are for a place this wide. A narrower one brings the stages closer together. */
const WIDE = 1600;
const GATES = { first: 250, last: 1450 };
const FIVE = [250, 560, 870, 1180, 1450];
const SIZES = {
  tall: { height: 392, middle: 172, wave: 30, card: 84, label: 124, drop: 332, fall: 62 },
  low: { height: 268, middle: 128, wave: 12, card: 62, label: 100, drop: 223, fall: 44 },
} as const;
/** The pile after the last stage, the newest on top. */
const PILE = [-1, 6, -9];
/** Photos that wait between two stages lie on each other, the newest on top. */
const STACK = [0, -7, 6, -12];
/** A photo that is left out breaks into this many pieces, in rows and columns. */
const PIECES = 3;
/** The ribbon ends under it. */
const END = 1520;

/**
 * The way of photos from Instagram to the end. A photo moves along the ribbon when its stage
 * changes, and nothing moves that did not happen. Behind the ribbon it is a list of the same
 * counts, which is what a narrow place shows. `photos` are newest first. `low` is for a page
 * with less room. A photo that is left out falls from the ribbon and bursts; its number stays.
 */
export function Pipeline({
  stages,
  photos = [],
  drops = [],
  ahead = 0,
  running,
  active,
  size = 'tall',
}: {
  stages: readonly Stage[];
  photos?: readonly FlowPhoto[];
  drops?: readonly Drop[];
  /** What still comes, as empty cards before the first stage. */
  ahead?: number;
  running: boolean;
  /** The stage where something happens right now. */
  active?: string | undefined;
  size?: keyof typeof SIZES;
}) {
  const gradient = useId();
  const place = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(WIDE);
  useEffect(() => {
    const element = place.current;
    if (!element) return;
    const watch = new ResizeObserver(() => element.clientWidth > 0 && setWidth(element.clientWidth));
    watch.observe(element);
    return () => watch.disconnect();
  }, []);
  // What was there already does not come in, fall or burst again when the screen is opened.
  const [before] = useState(() => new Map(photos.map((photo) => [photo.id, photo.dropped === true])));
  const { height, middle, wave, card, label, drop, fall } = SIZES[size];
  const scale = width / WIDE;
  /** Cards keep their size in a narrow place, so what stands beside a stage keeps its distance. */
  const beside = Math.max(scale, 0.72);
  const gates = (stages.length === FIVE.length ? FIVE : stages.map((_, i) => GATES.first + ((GATES.last - GATES.first) * i) / Math.max(1, stages.length - 1))).map(
    (x) => x * scale,
  );
  const y = (x: number) => middle + Math.sin(x / scale / 250) * wave;
  const points: [number, number][] = [];
  for (let x = -40; x <= END; x += 10) points.push([x * scale, y(x * scale)]);
  const ribbon = points.map((point) => point.join()).join(' ');
  /** How far along the ribbon a place is, which is a little more than its distance from the left. */
  const along = (x: number) => {
    let length = 0;
    for (let i = 1; i < points.length; i++) {
      const [[ax, ay], [bx, by]] = [points[i - 1]!, points[i]!];
      const step = Math.hypot(bx - ax, by - ay);
      if (bx >= x) return length + (step * (x - ax)) / (bx - ax);
      length += step;
    }
    return length;
  };
  const path = `path("M${points.map((point) => point.map((n) => n.toFixed(1)).join(' ')).join('L')}")`;
  const last = stages.length - 1;
  const writing = photos.some((photo) => photo.writing);
  const seen = new Map<string, number>();
  /** Where a photo stands: before its stage, behind it, or on the pile. */
  const stand = (photo: FlowPhoto, index: number) => {
    const key = `${photo.stage}:${photo.dropped ? 'out' : photo.passed ? 'through' : 'at'}`;
    const nth = seen.get(key) ?? 0;
    seen.set(key, nth + 1);
    const gate = gates[index]!;
    if (photo.dropped) return { x: gate, nth, shown: nth < 2 };
    if (photo.passed && index === last) return { x: Math.min(gate + 15 * scale, width - card * 0.9), nth, shown: nth < PILE.length };
    // The pile is wider than a card, so whoever waits for it stands further back.
    const room = card * 0.74 * beside;
    if (!photo.passed) return { x: gate - (index === last ? card * 1.25 : card * 0.74) * beside, nth, shown: nth === 0 };
    return { x: gate + room + nth * card * 0.13 * beside, nth, shown: nth < STACK.length };
  };
  return (
    <div className="sui-pipeline" data-running={running ? '' : undefined} data-size={size}>
      <div className="sui-flow" style={{ height }} ref={place}>
        <svg className="sui-ribbon" viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" aria-hidden="true">
          <defs>
            <linearGradient id={gradient} gradientUnits="userSpaceOnUse" x2={width}>
              <stop stopColor="#3b4bff" />
              <stop offset="0.38" stopColor="#9a27f0" />
              <stop offset="0.7" stopColor="#ff2b92" />
              <stop offset="1" stopColor="#ff9a3d" />
            </linearGradient>
          </defs>
          <polyline className="sui-ribbon-band" points={ribbon} stroke={`url(#${gradient})`} />
          <polyline className="sui-ribbon-dash" points={ribbon} transform={`translate(0 ${size === 'low' ? -23 : -31})`} />
          <polyline className="sui-ribbon-dash" points={ribbon} transform={`translate(0 ${size === 'low' ? 23 : 31})`} />
        </svg>
        {Array.from({ length: Math.min(2, ahead) }, (_, i) => {
          const x = gates[0]! - card * (0.74 + 1.3 * (i + 1)) * beside;
          return (
            <div
              key={`ahead${i}`}
              className="sui-flow-photo"
              data-ahead=""
              aria-hidden="true"
              style={{ offsetPath: path, offsetDistance: along(x), offsetRotate: `${Math.cos(x / scale / 250) * 6}deg` }}
            >
              <Icon name="images" />
            </div>
          );
        })}
        {photos.map((photo) => {
          const index = stages.findIndex((stage) => stage.id === photo.stage);
          // It burst before this screen was opened.
          if (index < 0 || (photo.dropped && before.get(photo.id))) return null;
          const { x, nth, shown } = stand(photo, index);
          const pile = photo.passed && index === last;
          const stack = photo.passed && !pile;
          const waiting = stack && nth === 0 ? (stages[index + 1]?.left ?? 0) - (writing ? 1 : 0) : 0;
          return (
            <div
              key={photo.id}
              className="sui-flow-photo"
              aria-hidden="true"
              data-dropped={photo.dropped ? '' : undefined}
              data-pile={pile ? '' : undefined}
              data-new={before.has(photo.id) ? undefined : ''}
              data-hidden={shown ? undefined : ''}
              style={{
                offsetPath: path,
                offsetDistance: along(x),
                translate: photo.dropped ? `${card * 0.48}px ${fall}px` : pile ? `0 ${card * 0.23}px` : undefined,
                '--rise': `${height - middle + card * 0.2}px`,
                offsetRotate: `${photo.dropped ? 0 : pile ? (PILE[nth] ?? 0) : stack ? (STACK[nth] ?? 0) : Math.cos(x / scale / 250) * 6}deg`,
                zIndex: photo.dropped ? 1 : pile ? 6 - nth : stack ? 5 - nth : 6,
              } as CSSProperties}
            >
              {photo.src ? <img src={photo.src} alt="" /> : <Icon name={stages[index]!.icon} />}
              {waiting > 1 && <em>{count(waiting)}</em>}
              {photo.dropped && <Burst src={photo.src} />}
              {photo.writing && (
                <span>
                  <i />
                  <i />
                </span>
              )}
            </div>
          );
        })}
        {stages.map((stage, index) => (
          <span
            key={stage.id}
            className="sui-gate"
            aria-hidden="true"
            hidden={index === last}
            data-active={stage.id === active ? '' : undefined}
            style={{ left: gates[index], top: y(gates[index]!) }}
          >
            <Icon name={stage.icon} />
          </span>
        ))}
        <ol className="sui-stages">
          {stages.map((stage, index) => (
            <li
              key={stage.id}
              data-active={stage.id === active ? '' : undefined}
              aria-current={stage.id === active ? 'step' : undefined}
              style={{ left: gates[index], top: y(gates[index]!) - label }}
            >
              <b>
                <Icon name={stage.icon} />
                {stage.label}
              </b>
              {stage.count !== undefined && (
                <span>
                  {count(stage.count)}장{stage.left ? `, 남은 사진 ${count(stage.left)}장` : ''}
                </span>
              )}
            </li>
          ))}
        </ol>
        {drops.length > 0 && (
          <ul className="sui-drops" style={{ top: drop }}>
            {drops.map((entry) => (
              <li key={entry.label} style={{ left: gates[stages.findIndex((stage) => stage.id === entry.stage)]! + card * 0.48 }}>
                <b>
                  {entry.label} {count(entry.count)}장
                </b>
                <span>{entry.detail}</span>
              </li>
            ))}
          </ul>
        )}
      </div>
    </div>
  );
}

/** The pieces of a photo, each flying the way it lay from the middle. */
function Burst({ src }: { src?: string | undefined }) {
  return (
    <span className="sui-burst">
      {Array.from({ length: PIECES * PIECES }, (_, i) => {
        const [column, row] = [i % PIECES, Math.floor(i / PIECES)];
        const [x, y] = [column - 1, row - 1];
        return (
          <i
            key={i}
            style={
              {
                ...(src ? { backgroundImage: `url("${src}")`, backgroundPosition: `${column * 50}% ${row * 50}%` } : {}),
                // The one in the middle goes up.
                '--x': `${x * 46 + (i % 2 ? 7 : -5)}px`,
                '--y': `${y * 40 - (i === 4 ? 46 : 8)}px`,
                '--turn': `${(x || 0.6) * (70 + i * 13)}deg`,
              } as CSSProperties
            }
          />
        );
      })}
    </span>
  );
}
