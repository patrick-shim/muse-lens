import { useEffect, useRef, useState } from 'react';
import { Facts, IconButton, Panel, Photo, PhotoButton, PhotoPicks, date, count, type Fact } from '../../../../../ui/src';
import type { FinishedPhoto } from '../../shared/view';
import { inEachLanguage, locale } from '../../../../../ui/src/words/language';
import { say } from '../../shared/words/say';

const SHOWN = 10;
const clock = (at: number) => new Date(at).toLocaleTimeString(locale(), { hour: 'numeric', minute: '2-digit' });
const seconds = (value: number) => say('{seconds} sec', { seconds: count(Math.round(value * 10) / 10) });
const STATE = inEachLanguage(() => ({ waiting: say('It waits for its turn to get a caption.'), writing: say('Its caption is being written.'), done: say('It was saved.') }));
const words = (photo: FinishedPhoto) => photo.text || STATE[photo.state];

/** The photos that are on the NAS, the newest first. One comes in when it is saved, and gets its caption there. */
export function Finished({ photos, onOpen }: { photos: readonly FinishedPhoto[]; onOpen: (id: string) => void }) {
  const shown = photos.slice(0, SHOWN);
  const [over, setOver] = useState<string>();
  const one = shown.find(({ id }) => id === over) ?? shown.find(({ text }) => text) ?? shown[0];
  return (
    <Panel className="finished" title={say('Finished photos')} action={<span className="sui-small sui-muted">{say('Last {photos}', { photos: SHOWN })}</span>}>
      <ol>
        {shown.map((photo) => (
          <li key={photo.id}>
            <PhotoButton
              src={photo.src}
              label={say('Enlarge: {words}', { words: words(photo) })}
              data-state={photo.state}
              data-on={photo === one ? '' : undefined}
              onMouseEnter={() => setOver(photo.id)}
              onFocus={() => setOver(photo.id)}
              onClick={() => onOpen(photo.id)}
            >
              {photo.state !== 'done' && <em>{photo.state === 'writing' ? say('Writing') : say('Waits for caption')}</em>}
            </PhotoButton>
          </li>
        ))}
        {Array.from({ length: SHOWN - shown.length }, (_, i) => (
          <li key={`empty${i}`} className="finished-empty" />
        ))}
      </ol>
      <div className="finished-about">
        <Lines className="lines">{one ? words(one) : say('Saved photos appear here one after another.')}</Lines>
        {one && <span className="sui-small sui-muted">{[one.savedAt === undefined ? '' : say('saved at {time}', { time: clock(one.savedAt) }), one.seconds === undefined ? '' : say('caption in {time}', { time: seconds(one.seconds) })].filter(Boolean).join(' · ')}</span>}
      </div>
    </Panel>
  );
}

/** One of them large, with all that was written about it. It lies beside the page of Instagram, never over it. */
export function Opened({ photos, id, onOpen, onClose }: { photos: readonly FinishedPhoto[]; id: string; onOpen: (id: string) => void; onClose: () => void }) {
  const at = photos.findIndex((photo) => photo.id === id);
  const photo = photos[at];
  useEffect(() => {
    const press = (event: KeyboardEvent) => {
      const next = event.key === 'ArrowLeft' ? photos[at - 1] : event.key === 'ArrowRight' ? photos[at + 1] : undefined;
      if (event.key === 'Escape') onClose();
      else if (next) onOpen(next.id);
    };
    addEventListener('keydown', press);
    return () => removeEventListener('keydown', press);
  });
  // It is no longer one of the last ten.
  useEffect(() => {
    if (!photo) onClose();
  });
  if (!photo) return null;
  const facts: Fact[] = [
    { label: say('Post'), value: photo.posted === undefined ? say('Photo {number}', { number: photo.slide }) : say('{date}, photo {number}', { date: date(new Date(photo.posted)), number: photo.slide }) },
    ...(photo.savedAt === undefined ? [] : [{ label: say('Saved at'), value: clock(photo.savedAt) }]),
    ...(photo.person === undefined ? [] : [{ label: say('People'), value: `${Math.round(photo.person * 100)}%` }]),
    ...(photo.computer ? [{ label: say('Caption'), value: [photo.computer, photo.seconds === undefined ? '' : seconds(photo.seconds)].filter(Boolean).join(', ') }] : []),
  ];
  return (
    <Panel className="opened">
      <Photo whole src={photo.src} />
      <div>
        <div className="opened-head">
          <h2>{say('Finished photos')}</h2>
          <span className="sui-small sui-muted">
            {at + 1} / {photos.length}
          </span>
          <IconButton icon="x" label={say('Close')} onClick={onClose} />
        </div>
        <p>{words(photo)}</p>
        <Facts way="line" facts={facts} />
        <PhotoPicks label={say('Other finished photos')} photos={photos.map((other) => ({ id: other.id, src: other.src, label: words(other) }))} current={photo.id} onPick={onOpen} />
      </div>
    </Panel>
  );
}

/** Words in whole lines: as many as there is room for, and then three dots. */
export function Lines({ children, className, ...rest }: { children: React.ReactNode; className: string; 'data-writing'?: '' | undefined }) {
  const place = useRef<HTMLDivElement>(null);
  const [lines, setLines] = useState(3);
  useEffect(() => {
    const element = place.current!;
    const watch = new ResizeObserver(() => setLines(Math.max(1, Math.floor(element.clientHeight / parseFloat(getComputedStyle(element).lineHeight)))));
    watch.observe(element);
    return () => watch.disconnect();
  }, []);
  return (
    <div className={className} ref={place} {...rest}>
      <p style={{ WebkitLineClamp: lines }}>{children}</p>
    </div>
  );
}
