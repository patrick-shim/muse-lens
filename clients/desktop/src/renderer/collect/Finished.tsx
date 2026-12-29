import { useEffect, useRef, useState } from 'react';
import { Facts, IconButton, Panel, Photo, PhotoButton, PhotoPicks, date, secondsPerPhoto, type Fact } from '../../../../../ui/src';
import type { FinishedPhoto } from '../../shared/view';

const SHOWN = 10;
const clock = (at: number) => new Date(at).toLocaleTimeString('ko-KR', { hour: 'numeric', minute: '2-digit' });
const seconds = (value: number) => secondsPerPhoto(value).replace('한 장에 ', '');
const STATE = { waiting: '캡션 차례를 기다립니다.', writing: '캡션을 쓰는 중입니다.', done: '저장했습니다.' } as const;
const words = (photo: FinishedPhoto) => photo.text || STATE[photo.state];

/** The photos that are on the NAS, the newest first. One comes in when it is saved, and gets its caption there. */
export function Finished({ photos, onOpen }: { photos: readonly FinishedPhoto[]; onOpen: (id: string) => void }) {
  const shown = photos.slice(0, SHOWN);
  const [over, setOver] = useState<string>();
  const one = shown.find(({ id }) => id === over) ?? shown.find(({ text }) => text) ?? shown[0];
  return (
    <Panel className="finished" title="처리된 사진" action={<span className="sui-small sui-muted">최근 {SHOWN}장</span>}>
      <ol>
        {shown.map((photo) => (
          <li key={photo.id}>
            <PhotoButton
              src={photo.src}
              label={`크게 보기: ${words(photo)}`}
              data-state={photo.state}
              data-on={photo === one ? '' : undefined}
              onMouseEnter={() => setOver(photo.id)}
              onFocus={() => setOver(photo.id)}
              onClick={() => onOpen(photo.id)}
            >
              {photo.state !== 'done' && <em>{photo.state === 'writing' ? '쓰는 중' : '캡션 대기'}</em>}
            </PhotoButton>
          </li>
        ))}
        {Array.from({ length: SHOWN - shown.length }, (_, i) => (
          <li key={`empty${i}`} className="finished-empty" />
        ))}
      </ol>
      <div className="finished-about">
        <Lines className="lines">{one ? words(one) : '사진이 저장되면 여기에 차례로 들어옵니다.'}</Lines>
        {one && <span className="sui-small sui-muted">{[one.savedAt === undefined ? '' : `${clock(one.savedAt)} 저장`, one.seconds === undefined ? '' : `캡션 ${seconds(one.seconds)}`].filter(Boolean).join(' · ')}</span>}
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
    { label: '포스트', value: `${photo.posted === undefined ? '' : `${date(new Date(photo.posted))}, `}${photo.slide}번째 사진` },
    ...(photo.savedAt === undefined ? [] : [{ label: '저장', value: clock(photo.savedAt) }]),
    ...(photo.person === undefined ? [] : [{ label: '사람', value: `${Math.round(photo.person * 100)}%` }]),
    ...(photo.computer ? [{ label: '캡션', value: [photo.computer, photo.seconds === undefined ? '' : seconds(photo.seconds)].filter(Boolean).join(', ') }] : []),
  ];
  return (
    <Panel className="opened">
      <Photo whole src={photo.src} />
      <div>
        <div className="opened-head">
          <h2>처리된 사진</h2>
          <span className="sui-small sui-muted">
            {at + 1} / {photos.length}
          </span>
          <IconButton icon="x" label="닫기" onClick={onClose} />
        </div>
        <p>{words(photo)}</p>
        <Facts way="line" facts={facts} />
        <PhotoPicks label="처리된 다른 사진" photos={photos.map((other) => ({ id: other.id, src: other.src, label: words(other) }))} current={photo.id} onPick={onOpen} />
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
