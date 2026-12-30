import { useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import { Button, Icon, Panel, Photo, Segmented, count } from '../../../../../ui/src';
import type { ChoiceView } from '../../shared/view';
import { PHOTO_CHOICES } from '../../shared/presentation';
import { ask } from '../parts/bridge';
import { say } from '../../shared/words/say';

const GAP = 14;

/** Which photos are saved: two answers, or the line between the photos dragged from one to the other. */
export function PhotoChoice({ view: { choice, busy, note, examples, judged }, dropped, onDraw, onDropped }: { view: ChoiceView; dropped: number; onDraw: () => void; onDropped: () => void }) {
  const row = useRef<HTMLDivElement>(null);
  /** Before which photo the line stands for each answer. */
  const cut = {
    any_trace: examples.filter((e) => e.strictest === undefined).length,
    person: examples.filter((e) => e.strictest !== 'person').length,
  };
  // A few photos stay small, and there is room behind the line for those that are saved.
  const places = Math.max(6, examples.length + (cut.person === examples.length ? 1 : 0));
  const [pulled, setPulled] = useState<number>();
  const at = pulled ?? cut[choice];
  const nearest = (place: number) => (Math.abs(place - cut.any_trace) <= Math.abs(place - cut.person) ? 'any_trace' : 'person');
  const pull = (event: PointerEvent) => {
    const box = row.current!.getBoundingClientRect();
    const place = ((event.clientX - box.left + GAP / 2) / (box.width + GAP)) * places;
    setPulled(Math.min(cut.person, Math.max(cut.any_trace, place)));
  };
  const left = `calc((100% + ${GAP}px) / ${places} * ${at} - ${GAP / 2}px)`;
  const preview = pulled === undefined ? choice : nearest(pulled);
  const choose = (next: 'any_trace' | 'person') => next !== choice && ask({ type: 'photo-choice', choice: next });
  return (
    <Panel className="choice" title={say('Photos to collect')} aria-busy={busy}>
      <p className="sui-muted">{say('Drag the line to choose which photos to collect. Below are recent photos as examples. The choice counts for all computers.')}</p>
      <div className="choice-head">
        <Segmented label={say('Photos to collect')} value={preview} onChange={choose} options={PHOTO_CHOICES} />
        {judged.all > 0 && (
          <b>
            {say('{kept} of the last {all} photos are collected', { all: count(judged.all), kept: count(judged[preview]) })}
          </b>
        )}
      </div>
      {note && (
        <p className="choice-note" role="status">
          <Icon name="clock" /> {note}
        </p>
      )}
      {examples.length === 0 ? (
        <p className="choice-none sui-muted">{say('Once photos are being collected, the checked ones appear here as examples.')}</p>
      ) : (
        <>
          <div className="choice-row" ref={row} style={{ gridTemplateColumns: `repeat(${places}, minmax(0, 1fr))` }}>
            {examples.map(({ src }, index) => (
              <Photo key={src} src={src} data-out={index + 0.5 < at ? '' : undefined} />
            ))}
            {at > 0 && (
              <span className="choice-out" style={{ right: `calc(100% - ${left.slice(5, -1)} + 29px)` }}>
                {say('Left out')}
              </span>
            )}
            <span className="choice-in" style={{ left: `calc(${left.slice(5, -1)} + 21px)` }}>
              <Icon name="check" /> {say('Collected photos')}
            </span>
            <i style={{ left }} />
            <div
              role="slider"
              tabIndex={0}
              className="choice-handle"
              style={{ left }}
              aria-label={say('Where to draw the line')}
              aria-valuemin={0}
              aria-valuemax={1}
              aria-valuenow={preview === 'person' ? 1 : 0}
              aria-valuetext={PHOTO_CHOICES.find((c) => c.value === preview)!.label}
              onPointerDown={(event) => event.currentTarget.setPointerCapture(event.pointerId)}
              onPointerMove={(event) => event.currentTarget.hasPointerCapture(event.pointerId) && pull(event)}
              onPointerUp={() => {
                if (pulled !== undefined) choose(nearest(pulled));
                setPulled(undefined);
              }}
              onPointerCancel={() => setPulled(undefined)}
              onKeyDown={(event: KeyboardEvent) => {
                const next = { ArrowLeft: 'any_trace', ArrowDown: 'any_trace', ArrowRight: 'person', ArrowUp: 'person' }[event.key] as 'any_trace' | 'person' | undefined;
                if (!next) return;
                event.preventDefault();
                choose(next);
              }}
            >
              <Icon name="grip-vertical" />
            </div>
          </div>
          <div className="choice-scale sui-small sui-muted">
            <span>{say('Nobody')}</span>
            <i />
            <span>{say('Clearly a person')}</span>
          </div>
        </>
      )}
      <div className="choice-more">
        <span className="sui-small sui-muted">
          {dropped > 0 ? say('Of the recent photos, {photos} were left out because nobody was seen in them. You can look whether some were left out by mistake.', { photos: count(dropped) }) : say('Photos that were left out because nobody was seen in them can be looked at for 2 weeks.')}
        </span>
        <Button icon="images" onClick={onDropped}>
          {say('Show the photos left out')}
        </Button>
      </div>
      <div className="choice-more">
        <span className="sui-small sui-muted">{say('You can decide with saved photos how many of the unclear ones to collect.')}</span>
        <Button icon="scan-search" onClick={onDraw}>
          {say('Set the line exactly')}
        </Button>
      </div>
    </Panel>
  );
}

