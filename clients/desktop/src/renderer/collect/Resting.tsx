import { Button, Icon } from '../../../../../ui/src';
import type { ScreenRest } from '../../shared/collecting';
import { ask } from '../parts/bridge';
import { say } from '../../shared/words/say';

/** A long rest. The clock runs, and what is read aloud stays the same meanwhile. */
export function Resting({ rest: { clock, at, then, refused, title, words, tone } }: { rest: ScreenRest }) {
  return (
    <section className="resting" data-tone={tone} aria-label={say('Resting')}>
      <p className="resting-clock" role="timer" aria-live="off">
        <span>
          <Icon name="clock" /> {say('Time left')}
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
      <Button title={say('It does not continue by itself when the time comes. Press Continue to go on.')} onClick={() => ask({ type: 'cancel-wait' })}>
        {say('Do not continue automatically')}
      </Button>
    </section>
  );
}
