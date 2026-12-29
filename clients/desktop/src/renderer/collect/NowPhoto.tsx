// The photo that is worked on, and the clock that stands there during a rest.
import { Icon, Panel, countdown, date, secondsPerPhoto, until } from '../../../../../ui/src';
import { RESULT, photoWay } from '../../shared/collecting';
import type { AppView, PhotosView } from '../../shared/view';
import { Lines } from './Finished';
import { OutlinedPhoto } from './OutlinedPhoto';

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
        <h2>쉬는 중</h2>
        <p>{until(new Date(end))}에 이어서 합니다.</p>
        <p className="sui-small sui-muted">계정을 지키려고 천천히 받고 있습니다. 그대로 두면 됩니다.</p>
      </div>
    </Panel>
  );
}

export function NowPhoto({ view: { run, engine } }: { view: AppView }) {
  const { now } = engine.photos;
  const words = now?.caption;
  const heading = run.state === 'working' || words?.writing ? '처리 중인 사진' : '마지막으로 처리한 사진';
  if (!now)
    return (
      <Panel className="now">
        <div className="now-frame">
          <Icon name="images" />
        </div>
        <div className="now-words">
          <h2>{heading}</h2>
          <p className="sui-small sui-muted">{run.state === 'working' ? '새 사진을 찾으면 여기에 보입니다.' : '아직 새 사진이 없습니다.'}</p>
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
        {left && <strong key={now.step}>{now.step === 'kept' ? '이미 있음' : '사람 없음'}</strong>}
      </div>
      <div className="now-words">
        <h2>{heading}</h2>
        <p className="sui-small sui-muted">
          {now.posted === undefined ? '포스트의' : `${date(new Date(now.posted))} 포스트,`} {now.slide}번째 사진
        </p>
        <PhotoWay now={now} photos={engine.photos} />
        <Lines className="lines now-caption" data-writing={words?.writing ? '' : undefined} key={words ? 'caption' : now.step}>
          {words ? words.text : step.words}
          {words?.writing && <i aria-hidden="true" />}
        </Lines>
        {words ? (
          <div className="now-who sui-small sui-muted">
            <span>
              <Icon name="cpu" /> {words.computer}
              {words.writing ? '에서 캡션 쓰는 중' : '에서 캡션을 썼습니다'}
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
              <Icon name={step.icon} /> {now.step === 'sent' && engine.photos.uncaptioned !== undefined ? '캡션 차례를 기다립니다' : '한 장씩 차례로 확인합니다'}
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
    <ol className="photo-way" aria-label="이 사진의 진행">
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
