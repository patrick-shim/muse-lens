import { useEffect, useId, useRef, useState, type CSSProperties } from 'react';
import { count } from '../words/format';
import { Icon, type IconName } from '../base/icons';
import { say } from '../words/say';
import { useFlowMotion, type Traveller, type Work } from './flow-motion';

export type Stage = {
  id: string;
  label: string;
  icon: IconName;
  /** Left out while it is not known. */
  count?: number | undefined;
  /** Photos that wait for this stage. */
  left?: number | undefined;
  /** What is seen of the work on a photo that comes to it. */
  work?: Work | undefined;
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

/** Photos that were left out at `stage`. `why` flies up where one bursts. One that is `known` keeps its colors. */
export type Drop = { label: string; count: number; detail: string; stage: string; why: string; known?: boolean };

/** All lengths are for a place this wide. A narrower one brings the stages closer together. */
const WIDE = 1600;
const GATES = { first: 250, last: 1450 };
const FIVE = [250, 560, 870, 1180, 1450];
const SIZES = {
  tall: { height: 392, middle: 172, wave: 30, card: 84, tallCard: 108, label: 124, drop: 332, fall: 62 },
  low: { height: 268, middle: 128, wave: 12, card: 62, tallCard: 80, label: 100, drop: 223, fall: 44 },
} as const;
/** The pile after the last stage, the newest on top. */
const PILE = [-1, 6, -9];
/** Photos that wait between two stages lie on each other, the newest on top. */
const STACK = [0, -7, 6, -12];
/** So many may be on their way to where they burst. */
const BURSTING = 6;
/** A photo that is left out breaks into this many pieces, in rows and columns. */
const PIECES = 3;
/** The speed of the stream, in pixels per second. */
const SPEED = 580;
/** The ribbon ends under it. */
const END = 1520;

/**
 * The way of photos from Instagram to the end. A photo floats along the ribbon to where it is by
 * now, and nothing is shown that did not happen: it may be a little behind, never ahead. The counts
 * are always those of now. `origin` is where new photos come from on the screen. Behind the ribbon it is a list of the same
 * counts, which is what a narrow place shows. `photos` are newest first. `low` is for a page
 * with less room. A photo that is left out falls from the ribbon and bursts; its number stays.
 */
export function Pipeline({
  stages,
  photos = [],
  drops = [],
  ahead = 0,
  running,
  lit = running,
  active,
  size = 'tall',
  origin,
}: {
  stages: readonly Stage[];
  photos?: readonly FlowPhoto[];
  drops?: readonly Drop[];
  /** What still comes, as empty cards before the first stage. */
  ahead?: number;
  running: boolean;
  /** The ribbon keeps its colors, also in a rest that ends by itself. */
  lit?: boolean;
  /** The stage where something happens right now. */
  active?: string | undefined;
  size?: keyof typeof SIZES;
  origin?: (() => DOMRect | undefined) | undefined;
}) {
  const place = useRef<HTMLDivElement>(null);
  const ghosts = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(WIDE);
  useEffect(() => {
    const element = place.current;
    if (!element) return;
    const watch = new ResizeObserver(() => element.clientWidth > 0 && setWidth(element.clientWidth));
    watch.observe(element);
    return () => watch.disconnect();
  }, []);
  // What was there already does not come in, fall or burst again when the screen is opened.
  const [before] = useState(() => new Map(photos.filter((photo) => arrived(photo, stages)).map((photo) => [photo.id, photo.dropped === true])));
  const { height, middle, wave, card, tallCard, label, drop, fall } = SIZES[size];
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
  const lean = (x: number) => Math.cos(x / scale / 250) * 6;
  /** The middle of a card lies on the ribbon. */
  const at = (x: number) => `${(x - card / 2).toFixed(1)}px ${(y(x) - tallCard / 2).toFixed(1)}px`;
  const last = stages.length - 1;
  const writing = photos.some((photo) => photo.writing);
  const seen = new Map<string, number>();
  /** Where a photo stands: before its stage, behind it, or on the pile. */
  const stand = (photo: FlowPhoto, index: number) => {
    const key = `${photo.stage}:${photo.dropped ? 'out' : photo.passed ? 'through' : 'at'}`;
    const nth = seen.get(key) ?? 0;
    seen.set(key, nth + 1);
    const gate = gates[index]!;
    if (photo.dropped) return { x: gate, nth, shown: nth < BURSTING };
    if (photo.passed && index === last) return { x: Math.min(gate + 15 * scale, width - card * 0.9), nth, shown: nth < PILE.length };
    // The pile is wider than a card, so whoever waits for it stands further back.
    const room = card * 0.74 * beside;
    if (!photo.passed) return { x: gate - (index === last ? card * 1.25 : card * 0.74) * beside, nth, shown: nth === 0 };
    return { x: gate + room + nth * card * 0.13 * beside, nth, shown: nth < STACK.length };
  };
  const cards = photos.flatMap((photo) => {
    const index = stages.findIndex((stage) => stage.id === photo.stage);
    // It burst before this screen was opened, or is still being fetched.
    if (index < 0 || !arrived(photo, stages) || (photo.dropped && before.get(photo.id))) return [];
    const pile = photo.passed === true && index === last;
    const stack = photo.passed === true && !pile;
    const { x, nth, shown } = stand(photo, index);
    return [{ photo, index, x, nth, shown, pile, stack, turn: pile ? (PILE[nth] ?? 0) : stack ? (STACK[nth] ?? 0) : photo.dropped ? 0 : undefined }];
  });
  const travellers: Traveller[] = cards.map(({ photo, x, turn, index }) => ({ id: photo.id, x, turn, stage: index, dropped: photo.dropped === true, old: before.has(photo.id) }));
  const joins = gates[0]! - card * 0.74 * beside;
  useFlowMotion(place, ghosts, { width, height, gates: gates.map((x, i) => ({ x, work: stages[i]!.work })), joins, card: { width: card, height: tallCard }, y, lean, most: SPEED * beside }, travellers, () => {
    const from = origin?.();
    const here = place.current!.getBoundingClientRect();
    return from
      ? { at: { x: from.x + from.width / 2 - here.x, y: from.y + from.height / 2 - here.y }, size: Math.min(2.6, Math.max(1, (from.height * 0.8) / tallCard)) }
      : { at: { x: joins + 34, y: height + card * 0.2 }, size: 0.55 };
  });
  /** Photos that wait behind a stage for the next one. The one that is worked on there does not wait. */
  const queues = stages.flatMap((stage, index) => {
    const left = (stages[index + 1]?.left ?? 0) - (writing ? 1 : 0);
    const top = left > 1 && cards.find(({ stack, nth, index: at }) => stack && nth === 0 && at === index);
    return top ? [{ id: stage.id, x: top.x, left }] : [];
  });
  return (
    <div className="sui-pipeline" data-running={running ? '' : undefined} data-lit={lit ? '' : undefined} data-size={size}>
      <div className="sui-flow" style={{ height }} ref={place}>
        <Ribbon width={width} height={height} points={ribbon} edge={size === 'low' ? 23 : 31} />
        {Array.from({ length: Math.min(2, ahead) }, (_, i) => {
          const x = gates[0]! - card * (0.74 + 1.3 * (i + 1)) * beside;
          return (
            <div
              key={`ahead${i}`}
              className="sui-flow-photo"
              data-ahead=""
              aria-hidden="true"
              style={{ translate: at(x), rotate: `${lean(x)}deg` }}
            >
              <Icon name="images" />
            </div>
          );
        })}
        {cards.map(({ photo, index, x, nth, shown, pile, stack, turn }) => {
          const out = photo.dropped ? drops.find((entry) => entry.stage === photo.stage) : undefined;
          return (
            <div
              key={photo.id}
              className="sui-flow-photo"
              aria-hidden="true"
              data-dropped={photo.dropped ? (out?.known ? 'known' : '') : undefined}
              data-pile={pile ? '' : undefined}
              data-photo={photo.id}
              data-hidden={shown ? undefined : ''}
              style={{
                translate: at(x),
                '--aside': `${card * 0.48}px`,
                '--fall': `${fall}px`,
                '--sink': `${card * 0.23}px`,
                rotate: `${turn ?? lean(x)}deg`,
                zIndex: photo.dropped ? 1 : pile ? 6 - nth : stack ? 5 - nth : 6,
              } as CSSProperties}
            >
              <Card photo={photo} icon={stages[index]!.icon} fresh={!before.has(photo.id)} pile={pile} why={out?.why} />
            </div>
          );
        })}
        <div ref={ghosts} />
        {queues.map(({ id, x, left }) => (
          <em key={id} className="sui-flow-waiting" aria-hidden="true" style={{ translate: `${x + card / 2}px ${y(x) - tallCard / 2}px` }}>
            {count(left)}
          </em>
        ))}
        {stages.map((stage, index) => (
          <span
            key={stage.id}
            className="sui-gate"
            data-gate={stage.id}
            aria-hidden="true"
            hidden={index === last}
            // The others are lit by the photo that comes to them.
            data-active={index === 0 && stage.id === active ? '' : undefined}
            style={{ left: gates[index], top: y(gates[index]!) }}
          >
            <Icon name={stage.icon} />
            <i className="sui-gate-lit">
              <Icon name={stage.icon} />
            </i>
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
                  {stage.left
                    ? say('{count} photo, {left} left|{count} photos, {left} left', { count: count(stage.count), left: count(stage.left) })
                    : say('{count} photo so far|{count} photos so far', { count: count(stage.count) })}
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
                  {say('{what}: {count}', { what: entry.label, count: count(entry.count) })}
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

function Ribbon({ width, height, points, edge }: { width: number; height: number; points: string; edge: number }) {
  const gradient = useId();
  return (
    <svg className="sui-ribbon" viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" aria-hidden="true">
      <defs>
        <linearGradient id={gradient} gradientUnits="userSpaceOnUse" x2={width}>
          <stop style={{ stopColor: 'var(--live-1)' }} />
          <stop offset="0.38" style={{ stopColor: 'var(--live-2)' }} />
          <stop offset="0.7" style={{ stopColor: 'var(--live-3)' }} />
          <stop offset="1" style={{ stopColor: 'var(--live-4)' }} />
        </linearGradient>
      </defs>
      <polyline className="sui-ribbon-band" points={points} stroke={`url(#${gradient})`} />
      <polyline className="sui-ribbon-dash" points={points} transform={`translate(0 ${-edge})`} />
      <polyline className="sui-ribbon-dash" points={points} transform={`translate(0 ${edge})`} />
    </svg>
  );
}

/** What is on a card: the photo, and what is seen of the work on it. */
function Card({ photo, icon, fresh, pile, why }: { photo: FlowPhoto; icon: IconName; fresh: boolean; pile: boolean; why: string | undefined }) {
  return (
    <>
      {!pile && photo.src && fresh && <i className="sui-flow-match" style={{ backgroundImage: `url("${photo.src}")` }} />}
      {photo.src ? <img src={photo.src} alt="" /> : <Icon name={icon} />}
      {(fresh || !pile) && (
        <>
          <i className="sui-flow-scan">
            <i />
          </i>
          <i className="sui-flow-mark">
            <Icon name="check" />
          </i>
        </>
      )}
      {photo.dropped && <Burst src={photo.src} />}
      {why && <strong>{why}</strong>}
      {photo.writing && (
        <span>
          <i />
          <i />
        </span>
      )}
    </>
  );
}

/** Whether there is a photo. One that is still being fetched is only seen at the first stage. */
const arrived = ({ src, stage }: FlowPhoto, stages: readonly Stage[]) => src !== undefined || stage !== stages[0]?.id;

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
