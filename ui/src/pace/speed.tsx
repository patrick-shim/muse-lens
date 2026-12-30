import { useEffect, useRef, useState, type PointerEvent, type ReactNode } from 'react';
import { DragLine } from '../parts/controls';
import { Tag } from '../parts/display';
import { Icon, type IconName } from '../base/icons';
import { secondsPerPhoto } from '../words/format';
import { inEachLanguage } from '../words/language';
import { say } from '../words/say';

export type Computer = {
  id: string;
  name: string;
  detail: string;
  icon: IconName;
  /** Seconds for one photo. Left out while it was not measured. */
  seconds?: number | undefined;
  /** `left_out` is there, and the owner does not want it. */
  state: 'using' | 'ready' | 'away' | 'left_out' | 'unknown';
  /** The photo it works on. */
  photo?: string | undefined;
  /** More words about the state, on hover. */
  note?: string | undefined;
  /** What can be done with it, at the end of the row. */
  end?: ReactNode;
};

const STATE = inEachLanguage(() => ({ using: say('In use'), ready: say('Ready'), away: say('Not reached'), left_out: say('Not used'), unknown: say('Not checked yet') }));

/**
 * Computers in the order they are used. With `onOrder` they can be dragged by the grip
 * or moved with the up and down keys. `limit` draws the line where one is too slow.
 */
export function SpeedList({
  computers,
  scale = 10,
  limit,
  onLimit,
  limitText = (seconds) => say('Pass on when slower than {seconds} sec', { seconds }),
  onOrder,
}: {
  computers: readonly Computer[];
  /** Seconds at the right end of the bars. */
  scale?: number;
  limit?: number | undefined;
  /** Makes the line draggable, from one second to the right end. */
  onLimit?: (seconds: number) => void;
  limitText?: (seconds: number) => string;
  onOrder?: (ids: string[]) => void;
}) {
  const list = useRef<HTMLOListElement>(null);
  const [said, setSaid] = useState('');
  const ids = computers.map((c) => c.id);
  const move = (id: string, to: number) => {
    const from = ids.indexOf(id);
    if (!onOrder || from < 0 || to < 0 || to >= ids.length || to === from) return;
    const next = ids.filter((other) => other !== id);
    next.splice(to, 0, id);
    onOrder(next);
    setSaid(say('{name}: number {place}', { name: computers[from]?.name ?? '', place: to + 1 }));
  };
  // A row moves in the document while it is dragged, which ends a pointer capture. So
  // the window is listened to, and always with the newest order.
  const latest = useRef(move);
  latest.current = move;
  const release = useRef<() => void>(undefined);
  useEffect(() => () => release.current?.(), []);
  const dragTo = (id: string, y: number) => {
    const rows = [...(list.current?.children ?? [])];
    const to = rows.findIndex((row) => {
      const box = row.getBoundingClientRect();
      return y >= box.top && y < box.bottom;
    });
    if (to >= 0) latest.current(id, to);
  };
  const grab = (id: string, event: PointerEvent) => {
    release.current?.();
    const pointer = event.pointerId;
    const moved = (next: globalThis.PointerEvent) => {
      if (next.pointerId === pointer) dragTo(id, next.clientY);
    };
    const ended = (next: globalThis.PointerEvent) => {
      if (next.pointerId === pointer) release.current?.();
    };
    addEventListener('pointermove', moved);
    addEventListener('pointerup', ended);
    addEventListener('pointercancel', ended);
    release.current = () => {
      removeEventListener('pointermove', moved);
      removeEventListener('pointerup', ended);
      removeEventListener('pointercancel', ended);
      release.current = undefined;
    };
  };
  const share = (seconds: number) => `${Math.min(100, (seconds / scale) * 100)}%`;
  return (
    <div className="sui-speeds">
      {limit !== undefined && onLimit && (
        // Over the bars of all rows, so it stands where the slow ones reach across it.
        <div className="sui-speed-limit">
          <u aria-hidden="true" style={{ left: share(limit) }} />
          <DragLine label={say('Limit for passing on')} min={0} atLeast={1} max={scale} value={limit} onChange={onLimit} text={limitText} />
        </div>
      )}
      <ol ref={list} aria-label={say('Order of use')}>
        {computers.map((computer, index) => (
          <li key={computer.id} className="sui-speed" data-state={computer.state}>
            {onOrder && computers.length > 1 ? (
              <button
                type="button"
                className="sui-speed-grip"
                aria-label={say('Change the place of {name}. Move it with the up and down arrows', { name: computer.name })}
                onPointerDown={(event) => grab(computer.id, event)}
                onKeyDown={(event) => {
                  const step = { ArrowUp: -1, ArrowDown: 1 }[event.key];
                  if (step === undefined) return;
                  event.preventDefault();
                  move(computer.id, index + step);
                }}
              >
                <Icon name="grip-vertical" />
              </button>
            ) : (
              <span />
            )}
            <span className="sui-speed-icon">
              <Icon name={computer.icon} />
            </span>
            <div className="sui-speed-name">
              <h2>{computer.name}</h2>
              <div className="sui-small sui-muted">{computer.detail}</div>
            </div>
            <div className="sui-speed-measure">
              <div className="sui-speed-bar" aria-hidden="true">
                {computer.seconds !== undefined && <i style={{ width: share(computer.seconds) }} />}
              </div>
              {computer.photo && computer.seconds !== undefined && (
                <img src={computer.photo} alt="" style={{ left: share(computer.seconds) }} />
              )}
              <b style={{ left: share(computer.seconds ?? 0) }} data-photo={computer.photo ? '' : undefined} data-far={(computer.seconds ?? 0) > scale * 0.75 ? '' : undefined}>
                {computer.seconds === undefined ? say('Not measured yet') : secondsPerPhoto(computer.seconds)}
              </b>
            </div>
            <span className="sui-speed-state" title={computer.note}>
              <Tag
                {...(computer.state === 'using'
                  ? { tone: 'select' as const }
                  : computer.state === 'away'
                    ? { tone: 'warn' as const }
                    : {})}
              >
                {STATE[computer.state]}
              </Tag>
              {computer.end}
            </span>
          </li>
        ))}
      </ol>
      <div className="sui-sr" aria-live="polite">
        {said}
      </div>
    </div>
  );
}
