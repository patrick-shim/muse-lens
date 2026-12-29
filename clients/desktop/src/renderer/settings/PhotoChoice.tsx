import { useRef, useState, type KeyboardEvent, type PointerEvent } from 'react';
import { Button, Icon, Panel, Photo, Segmented, count } from '../../../../../ui/src';
import type { ChoiceView } from '../../shared/view';
import { PHOTO_CHOICES } from '../../shared/presentation';
import { ask } from '../parts/bridge';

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
    <Panel className="choice" title="받을 사진" aria-busy={busy}>
      <p className="sui-muted">선을 끌어 받을 사진을 고르세요. 아래는 최근 사진으로 보여 주는 예이고, 모든 컴퓨터에 똑같이 적용됩니다.</p>
      <div className="choice-head">
        <Segmented label="받을 사진" value={preview} onChange={choose} options={PHOTO_CHOICES} />
        {judged.all > 0 && (
          <b>
            최근 {count(judged.all)}장 중 {count(judged[preview])}장을 받습니다
          </b>
        )}
      </div>
      {note && (
        <p className="choice-note" role="status">
          <Icon name="clock" /> {note}
        </p>
      )}
      {examples.length === 0 ? (
        <p className="choice-none sui-muted">사진을 받기 시작하면 확인한 사진이 여기에 예로 보입니다.</p>
      ) : (
        <>
          <div className="choice-row" ref={row} style={{ gridTemplateColumns: `repeat(${places}, minmax(0, 1fr))` }}>
            {examples.map(({ src }, index) => (
              <Photo key={src} src={src} data-out={index + 0.5 < at ? '' : undefined} />
            ))}
            {at > 0 && (
              <span className="choice-out" style={{ right: `calc(100% - ${left.slice(5, -1)} + 29px)` }}>
                받지 않음
              </span>
            )}
            <span className="choice-in" style={{ left: `calc(${left.slice(5, -1)} + 21px)` }}>
              <Icon name="check" /> 받음
            </span>
            <i style={{ left }} />
            <div
              role="slider"
              tabIndex={0}
              className="choice-handle"
              style={{ left }}
              aria-label="받을 사진의 기준"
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
            <span>사람 없음</span>
            <i />
            <span>사람이 또렷함</span>
          </div>
        </>
      )}
      <div className="choice-more">
        <span className="sui-small sui-muted">
          {dropped > 0 ? `최근 ${count(dropped)}장은 사람이 보이지 않아 받지 않았습니다. 잘못 뺀 사진이 있는지 볼 수 있습니다.` : '사람이 보이지 않아 받지 않은 사진은 2주 동안 다시 볼 수 있습니다.'}
        </span>
        <Button icon="images" onClick={onDropped}>
          받지 않은 사진 보기
        </Button>
      </div>
      <div className="choice-more">
        <span className="sui-small sui-muted">애매한 사진을 어디까지 받을지 저장된 사진을 보며 정할 수 있습니다.</span>
        <Button icon="scan-search" onClick={onDraw}>
          기준 자세히 정하기
        </Button>
      </div>
    </Panel>
  );
}

