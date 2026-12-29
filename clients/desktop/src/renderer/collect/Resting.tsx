import { Button, Icon } from '../../../../../ui/src';
import type { ScreenRest } from '../../shared/collecting';
import { ask } from '../parts/bridge';

/** A long rest. The clock runs, and what is read aloud stays the same meanwhile. */
export function Resting({ rest: { clock, at, then, refused, title, words, tone } }: { rest: ScreenRest }) {
  return (
    <section className="resting" data-tone={tone} aria-label="쉬는 중">
      <p className="resting-clock" role="timer" aria-live="off">
        <span>
          <Icon name="clock" /> 남은 시간
        </span>
        <b>{clock}</b>
      </p>
      <div className="resting-words">
        <h2>
          {at} {then && <span>{then}</span>}
        </h2>
        {refused && <small>{refused}</small>}
        <p className="resting-why">
          <b>{title}.</b> {words}
        </p>
      </div>
      <Button title="정해진 때가 되어도 저절로 이어서 받지 않습니다. 계속을 누르면 이어서 받습니다." onClick={() => ask({ type: 'cancel-wait' })}>
        자동으로 이어서 하지 않기
      </Button>
    </section>
  );
}
