// One photo over the whole page: the photo, those beside it, and what is known of it.
import { useEffect, useLayoutEffect, useRef } from 'react';
import { Avatar, ButtonLink, Facts, Icon, IconButton, Notice, Photo, PhotoPicks, Skeleton, Tag, count, date, fileSize, requestProblem, type Fact } from 'muselens-ui';
import type { GalleryPhoto, PhotoDetail } from '../../../generated/web-v1';
import { ToTrash } from '../cleanup/to-trash';
import { Captions } from './caption';
import { photoPath, usePhoto } from './data';

const BESIDE = 8;
/** So far a finger has to move to mean the next photo. */
const SWIPE = 60;
/** `2026-12-24` as the day that the server counted, whatever the clock of this computer. */
const day = (text: string) => {
  const [year = 0, month = 1, of = 1] = text.split('-').map(Number);
  return date(new Date(year, month - 1, of));
};

/** The large picture, over the small one until it is there. */
function Large({ id, photo, alt }: { id: number; photo: PhotoDetail | GalleryPhoto | undefined; alt: string }) {
  const shape = photo?.width && photo.height ? `${photo.width} / ${photo.height}` : undefined;
  return (
    <Photo
      whole
      src={photoPath(id, '/thumb/1600')}
      alt={alt}
      none="이 사진을 보여 줄 수 없습니다. NAS가 켜져 있는지 확인하거나 원본을 내려받아 보세요."
      style={{ aspectRatio: shape, backgroundImage: `url(${photoPath(id, '/thumb/400')})` }}
    />
  );
}

/** What is known of the photo, with its files and the photos that belong to it. */
function factsOf(photo: PhotoDetail, onShow: (id: number) => void, readAgain: () => Promise<void>): Fact[] {
  const facts: Fact[] = [];
  if (photo.posts.length > 1)
    facts.push({
      label: `포스트 ${count(photo.posts.length)}개`,
      value: (
        <div className="gal-posts">
          {photo.posts.map((one) => (
            <a key={`${one.url} ${one.slide}`} href={one.url} target="_blank" rel="noreferrer">
              {one.username} {one.posted_on && day(one.posted_on)}, {one.slide}번째 사진
            </a>
          ))}
        </div>
      ),
    });
  for (const one of photo.edited ?? [])
    facts.push({
      id: `photo ${one.id}`,
      label: one.original ? '원본' : '편집한 사진',
      value: (
        <button type="button" className="gal-other" onClick={() => onShow(one.id)}>
          <Photo src={photoPath(one.id, '/thumb/400')} />
          {one.original ? '편집하기 전 사진 보기' : '편집한 사진 보기'}
        </button>
      ),
    });
  for (const where of photo.places)
    facts.push({
      id: `place ${where.place}`,
      label: '파일',
      value: (
        <>
          <b>{where.name}</b>
          <span className="sui-small sui-muted">{where.folder} 폴더</span>
          <ToTrash photo={photo} file={where} readAgain={readAgain} />
        </>
      ),
    });
  facts.push({ label: '크기', value: [photo.width && photo.height ? `${photo.width} × ${photo.height}` : '', fileSize(photo.bytes)].filter(Boolean).join(', ') });
  if (photo.added_at) facts.push({ label: '저장한 날', value: date(new Date(photo.added_at)) });
  if (photo.places.length === 0)
    facts.push({
      label: '상태',
      value: photo.in_trash ? (
        <>
          <Tag tone="warn">휴지통에 있음</Tag> <a href="/app/cleanup?view=trash">휴지통 열기</a>
        </>
      ) : (
        <>
          <Tag tone="warn">NAS에 없음</Tag>
          {photo.removed_at && ` ${date(new Date(photo.removed_at))}에 확인`}
        </>
      ),
    });
  return facts;
}

export function Viewer({
  id,
  photos,
  more,
  back,
  place,
  editing,
  onEditing,
  onShow,
  onClose,
  onChanged,
}: {
  id: number;
  photos: readonly GalleryPhoto[];
  /** The list goes on after these, and the rest is being read. */
  more: boolean;
  /** The list it was opened from. */
  back: string;
  place: string | undefined;
  editing: boolean;
  onEditing: (editing: boolean) => void;
  onShow: (id: number) => void;
  onClose: () => void;
  onChanged: (photo: PhotoDetail) => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const strip = useRef<HTMLUListElement>(null);
  const finger = useRef<number>(undefined);
  const { photo, problem, setPhoto, read } = usePhoto(id);
  const at = photos.findIndex((one) => one.id === id);
  const listed = photos[at];
  const [before, after] = [photos[at - 1], at < 0 ? undefined : photos[at + 1]];
  // At the end of what was read the wish is kept until the next photo is there.
  const wanted = useRef<number>(undefined);
  const forth = at >= 0 && (after !== undefined || more);
  const go = (to: 'before' | 'after') => {
    const photo = to === 'before' ? before : after;
    if (photo) onShow(photo.id);
    else if (to === 'after' && forth) wanted.current = id;
  };
  useEffect(() => {
    const wish = wanted.current;
    if (wish === undefined || (wish === id && !after)) return;
    wanted.current = undefined;
    if (wish === id && after) onShow(after.id);
  }, [id, after?.id]);
  const beside = at < 0 ? [] : photos.slice(Math.max(0, at - BESIDE), at + BESIDE + 1);

  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    // So the focus goes back to where it was.
    return () => element?.close();
  }, []);
  useEffect(() => {
    strip.current?.querySelector('[aria-current]')?.scrollIntoView({ block: 'nearest', inline: 'center' });
    // The next one is there before it is asked for.
    if (after) new Image().src = photoPath(after.id, '/thumb/1600');
  }, [id, after?.id]);
  useEffect(() => {
    const keys = (event: KeyboardEvent) => {
      const typing = event.target instanceof HTMLTextAreaElement;
      const to = ({ ArrowLeft: before && 'before', ArrowRight: forth && 'after' } as const)[event.key];
      // A question over the photo is answered first.
      if (dialog.current?.querySelector('dialog[open]')) return;
      if (typing || !to || event.metaKey || event.ctrlKey || event.altKey) return;
      event.preventDefault();
      go(to);
    };
    addEventListener('keydown', keys);
    return () => removeEventListener('keydown', keys);
  });

  const trashed = photo?.places.length === 0 && photo.in_trash ? photo : undefined;
  useEffect(() => void (trashed && onChanged(trashed)), [trashed]);

  const post = photo?.posts[0];
  const username = post?.username ?? listed?.username ?? undefined;
  const folder = photo?.places[0]?.folder ?? listed?.folder;
  const name = username ?? folder ?? '사진';
  const postedOn = post?.posted_on ?? listed?.posted_on;
  const words = problem && requestProblem(problem.code);
  return (
    <dialog
      ref={dialog}
      className="gal-viewer"
      aria-label="사진 크게 보기"
      onCancel={(event) => {
        // React also tells of a question over the photo that is called off.
        if (event.target !== event.currentTarget) return;
        event.preventDefault();
        onClose();
      }}
    >
      <div className="gal-stage">
        <div className="gal-bar">
          <button type="button" onClick={onClose}>
            <Icon name="chevron-left" />
            {back}
          </button>
          {place && <span>{place}</span>}
        </div>
        <div
          className="gal-large"
          onTouchStart={(event) => (finger.current = event.touches.length === 1 ? event.touches[0]?.clientX : undefined)}
          onTouchEnd={(event) => {
            const moved = (event.changedTouches[0]?.clientX ?? 0) - (finger.current ?? NaN);
            const to = moved > SWIPE ? 'before' : moved < -SWIPE ? 'after' : undefined;
            if (to) go(to);
          }}
        >
          <IconButton icon="chevron-left" label="앞 사진" disabled={!before} onClick={() => go('before')} />
          <Large key={id} id={id} photo={photo ?? listed} alt={photo?.caption?.text ?? listed?.caption ?? '캡션이 없는 사진'} />
          <IconButton icon="chevron-right" label="다음 사진" disabled={!forth} onClick={() => go('after')} />
        </div>
        {beside.length > 1 && (
          <PhotoPicks
            className="gal-strip"
            ref={strip}
            label="옆 사진"
            photos={beside.map((one) => ({ id: one.id, src: photoPath(one.id, '/thumb/400'), label: one.caption ?? '캡션이 없는 사진' }))}
            current={id}
            onPick={onShow}
          />
        )}
      </div>
      <div className="gal-side">
        <div className="gal-who">
          <Avatar name={name} letter={folder} size={48} />
          <div>
            <b className="sui-name">{name}</b>
            <span className="sui-small sui-muted">
              {postedOn ? `${day(postedOn)} 포스트${post ? `, ${post.slide}번째 사진` : ''}` : '포스트가 없는 사진'}
            </span>
          </div>
          {post && (
            <ButtonLink icon="external-link" href={post.url} target="_blank" rel="noreferrer">
              포스트 보기
            </ButtonLink>
          )}
        </div>
        {words && (
          <Notice tone="warn" title={problem.status === 404 ? '이 사진을 찾지 못했습니다' : words.title}>
            {problem.retryable ? '저절로 다시 읽습니다.' : undefined}
          </Notice>
        )}
        {!photo && !problem && <Skeleton height={180} />}
        {photo && (
          <>
            <Captions
              key={id}
              photo={photo}
              editing={editing}
              onEditing={onEditing}
              readAgain={read}
              onChanged={(now) => {
                setPhoto(now);
                onChanged(now);
              }}
            />
            <section>
              <h2>사진 정보</h2>
              <Facts way="rows" className="gal-facts" facts={factsOf(photo, onShow, read)} />
              {photo.places.length > 0 && (
                <ButtonLink icon="save" href={photoPath(id, '/original')} download>
                  원본 내려받기
                </ButtonLink>
              )}
            </section>
          </>
        )}
      </div>
    </dialog>
  );
}
