// One photo over the whole page: the photo, those beside it, and what is known of it.
import { useEffect, useLayoutEffect, useRef } from 'react';
import { Avatar, ButtonLink, Facts, Icon, IconButton, Notice, Photo, PhotoPicks, Skeleton, Tag, date, fileSize, requestProblem, type Fact } from 'muselens-ui';
import type { GalleryPhoto, PhotoDetail } from '../../../generated/web-v1';
import { Link } from '../base/link';
import { leadsTo } from '../frame/screens';
import { ToTrash } from '../cleanup/to-trash';
import { Captions } from './caption';
import { photoPath, usePhoto } from './data';
import { say } from '../words/say';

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
      none={say('This photo cannot be shown. See whether the NAS is on, or download the original.')}
      style={{ aspectRatio: shape, backgroundImage: `url(${photoPath(id, '/thumb/400')})` }}
    />
  );
}

/** What is known of the photo, with its files and the photos that belong to it. */
function factsOf(photo: PhotoDetail, onShow: (id: number) => void, readAgain: () => Promise<void>): Fact[] {
  const facts: Fact[] = [];
  if (photo.posts.length > 1)
    facts.push({
      label: say('{count} post|{count} posts', { count: photo.posts.length }),
      value: (
        <div className="gal-posts">
          {photo.posts.map((one) => (
            <a key={`${one.url} ${one.slide}`} href={one.url} target="_blank" rel="noreferrer">
              {[one.username, one.posted_on && day(one.posted_on), say('photo {number}', { number: one.slide })].filter(Boolean).join(', ')}
            </a>
          ))}
        </div>
      ),
    });
  for (const one of photo.edited ?? [])
    facts.push({
      id: `photo ${one.id}`,
      label: one.original ? say('Original') : say('Edited photo'),
      value: (
        <button type="button" className="gal-other" onClick={() => onShow(one.id)}>
          <Photo src={photoPath(one.id, '/thumb/400')} />
          {one.original ? say('See it before it was edited') : say('See the edited photo')}
        </button>
      ),
    });
  for (const where of photo.places)
    facts.push({
      id: `place ${where.place}`,
      label: say('File'),
      value: (
        <>
          <b>{where.name}</b>
          <span className="sui-small sui-muted">{say('Folder {folder}', { folder: where.folder })}</span>
          <ToTrash photo={photo} file={where} readAgain={readAgain} />
        </>
      ),
    });
  facts.push({ label: say('Size'), value: [photo.width && photo.height ? `${photo.width} × ${photo.height}` : '', fileSize(photo.bytes)].filter(Boolean).join(', ') });
  if (photo.added_at) facts.push({ label: say('Day saved'), value: date(new Date(photo.added_at)) });
  if (photo.places.length === 0)
    facts.push({
      label: say('State'),
      value: photo.in_trash ? (
        <>
          <Tag tone="warn">{say('In the trash')}</Tag> <Link href={leadsTo('cleanup', 'trash')}>{say('Open the trash')}</Link>
        </>
      ) : (
        <>
          <Tag tone="warn">{say('Not on the NAS')}</Tag>
          {photo.removed_at && ` ${say('Seen on {day}', { day: date(new Date(photo.removed_at)) })}`}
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
  const name = username ?? folder ?? say('A photo');
  const postedOn = post?.posted_on ?? listed?.posted_on;
  const words = problem && requestProblem(problem.code);
  return (
    <dialog
      ref={dialog}
      className="gal-viewer"
      aria-label={say('Photo')}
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
          <IconButton icon="chevron-left" label={say('Photo before')} disabled={!before} onClick={() => go('before')} />
          <Large key={id} id={id} photo={photo ?? listed} alt={photo?.caption?.text ?? listed?.caption ?? say('Photo without a caption')} />
          <IconButton icon="chevron-right" label={say('Next photo')} disabled={!forth} onClick={() => go('after')} />
        </div>
        {beside.length > 1 && (
          <PhotoPicks
            className="gal-strip"
            ref={strip}
            label={say('Photos beside it')}
            photos={beside.map((one) => ({ id: one.id, src: photoPath(one.id, '/thumb/400'), label: one.caption ?? say('Photo without a caption') }))}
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
              {postedOn ? [say('Post of {day}', { day: day(postedOn) }), post && say('photo {number}', { number: post.slide })].filter(Boolean).join(', ') : say('Photo without a post')}
            </span>
          </div>
          {post && (
            <ButtonLink icon="external-link" href={post.url} target="_blank" rel="noreferrer">
              {say('See the post')}
            </ButtonLink>
          )}
        </div>
        {words && (
          <Notice tone="warn" title={problem.status === 404 ? say('This photo was not found') : words.title}>
            {problem.retryable ? say('It is read again by itself.') : undefined}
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
              <h2>{say('About the photo')}</h2>
              <Facts way="rows" className="gal-facts" facts={factsOf(photo, onShow, read)} />
              {photo.places.length > 0 && (
                <ButtonLink icon="save" href={photoPath(id, '/original')} download>
                  {say('Download the original')}
                </ButtonLink>
              )}
            </section>
          </>
        )}
      </div>
    </dialog>
  );
}
