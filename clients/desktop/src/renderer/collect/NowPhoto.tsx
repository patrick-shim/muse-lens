// The photo that is worked on, and the clock that stands there during a rest.
import { Icon, Panel, atTime, countdown, date, secondsPerPhoto } from '../../../../../ui/src';
import { RESULT, photoWay } from '../../shared/collecting';
import type { AppView, PhotosView } from '../../shared/view';
import { Lines } from './Finished';
import { OutlinedPhoto } from './OutlinedPhoto';
import { say } from '../../shared/words/say';

/** A rest as a clock that runs down, so it is never taken for work that hangs. */
export function Rest({ from, until: end, now }: { from: number; until: number; now: number }) {
  const left = Math.max(0, end - now);
  return (
    <Panel className="rest">
      <div className="rest-clock" role="timer">
        <svg viewBox="0 0 120 120" aria-hidden="true">
          <circle cx="60" cy="60" r="54" />
          <circle cx="60" cy="60" r="54" pathLength={100} strokeDasharray={`${(left / (end - from)) * 100} 100`} />
        </svg>
        <b>{countdown(left / 1000)}</b>
      </div>
      <div>
        <h2>{say('Resting')}</h2>
        <p>{say('It goes on {when}.', { when: atTime(new Date(end)) })}</p>
        <p className="sui-small sui-muted">{say('It collects slowly to protect your account. There is nothing you have to do.')}</p>
      </div>
    </Panel>
  );
}

export function NowPhoto({ view: { run, engine } }: { view: AppView }) {
  const { now } = engine.photos;
  const words = now?.caption;
  const heading = run.state === 'working' || words?.writing ? say('Present photo') : say('Last photo');
  if (!now)
    return (
      <Panel className="now">
        <div className="now-frame">
          <Icon name="images" />
        </div>
        <div className="now-words">
          <h2>{heading}</h2>
          <p className="sui-small sui-muted">{run.state === 'working' ? say('New photos appear here as they are found.') : say('There are no new photos yet.')}</p>
        </div>
      </Panel>
    );
  const step = RESULT[now.step];
  const left = now.step === 'kept' || now.step === 'no_person';
  return (
    <Panel className="now">
      <div className="now-frame" data-step={now.caption ? 'caption' : now.step} data-left={left ? '' : undefined}>
        {now.src ? <OutlinedPhoto key={now.id} src={now.src} {...(now.outline ? { outline: now.outline } : {})} {...(now.person === undefined ? {} : { person: now.person })} /> : <Icon name="save" />}
        {now.src && now.step === 'person' && now.person === undefined && run.state === 'working' && <i className="now-scan" />}
        {left && <strong key={now.step}>{now.step === 'kept' ? say('There already') : say('No people')}</strong>}
      </div>
      <div className="now-words">
        <h2>{heading}</h2>
        <p className="sui-small sui-muted">
          {now.posted === undefined ? say('Photo {number} of a post', { number: now.slide }) : say('Photo {number} of the post of {date}', { date: date(new Date(now.posted)), number: now.slide })}
        </p>
        <PhotoWay now={now} photos={engine.photos} />
        <Lines className="lines now-caption" data-writing={words?.writing ? '' : undefined} key={words ? 'caption' : now.step}>
          {words ? words.text : step.words}
          {words?.writing && <i aria-hidden="true" />}
        </Lines>
        {words ? (
          <div className="now-who sui-small sui-muted">
            <span>
              <Icon name="cpu" /> {words.writing ? say('{computer} is writing the caption', { computer: words.computer }) : say('{computer} wrote the caption', { computer: words.computer })}
            </span>
            {words.seconds !== undefined && (
              <span>
                <Icon name="clock" /> {secondsPerPhoto(words.seconds)}
              </span>
            )}
          </div>
        ) : (
          <div className="now-who sui-small sui-muted">
            <span>
              <Icon name={step.icon} /> {now.step === 'sent' && engine.photos.uncaptioned !== undefined ? say('Waiting for its turn to get a caption') : say('Photos are checked one after another')}
            </span>
          </div>
        )}
      </div>
    </Panel>
  );
}

/** How far this one photo is. */
function PhotoWay({ now, photos }: { now: NonNullable<PhotosView['now']>; photos: PhotosView }) {
  return (
    <ol className="photo-way" aria-label={say('Progress of this photo')}>
      {photoWay(now, photos).map(({ stage, label, short, icon, state }) => (
        <li key={stage} data-state={state} title={label} aria-current={state === 'now' ? 'step' : undefined}>
          <span>
            <Icon name={state === 'done' ? 'check' : state === 'out' ? 'x' : icon} />
          </span>
          <em>{short}</em>
        </li>
      ))}
    </ol>
  );
}
