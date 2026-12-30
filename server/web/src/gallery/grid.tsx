// The photos of a list in rows. Some thousands of them may have been read, so a photo is drawn
// again only when it changed, and the rows are put in groups of which the browser leaves out those
// that are far away.
import { memo, useLayoutEffect, useRef, useState, type CSSProperties } from 'react';
import { IconButton, PhotoButton } from 'muselens-ui';
import type { GalleryPhoto } from '../../../generated/web-v1';
import { photoPath } from './data';
import { inRows, type Room } from './rows';
import { say } from '../words/say';

type Open = (id: number, editing?: boolean) => void;
/** Nobody has read the size yet. Most photos of posts are like this. */
const USUAL = 4 / 5;
const shape = (photo: GalleryPhoto) =>
  Math.min(2.4, Math.max(0.45, photo.width && photo.height ? photo.width / photo.height : USUAL));

const Tile = memo(function Tile({
  photo,
  captions,
  onOpen,
}: {
  photo: GalleryPhoto;
  captions: boolean;
  onOpen: Open;
}) {
  const alt = photo.caption ?? say('Photo without a caption');
  return (
    <div role="listitem" className="gal-tile" style={{ '--shape': shape(photo) } as CSSProperties}>
      <div className="gal-picture">
        <PhotoButton lazy src={photoPath(photo.id, '/thumb/400')} id={`photo-${photo.id}`} label={say('{caption}, open', { caption: alt })} onClick={() => onOpen(photo.id)} />
        <IconButton className="gal-quick" tone="plain" icon="pencil" label={say('Edit the caption')} onClick={() => onOpen(photo.id, true)} />
      </div>
      {captions && <p data-none={photo.caption ? undefined : ''}>{photo.caption ?? say('No caption')}</p>}
    </div>
  );
});

/** The rows of one group. */
const Rows = memo(
  function Rows({ photos, height, captions, onOpen }: { photos: readonly GalleryPhoto[]; height: number; captions: boolean; onOpen: Open }) {
    return (
      <div className="gal-rows" style={{ containIntrinsicHeight: `auto ${Math.round(height)}px` }}>
        {photos.map((photo) => (
          <Tile key={photo.id} photo={photo} captions={captions} onOpen={onOpen} />
        ))}
      </div>
    );
  },
  (before, now) =>
    before.captions === now.captions &&
    before.onOpen === now.onOpen &&
    before.height === now.height &&
    before.photos.length === now.photos.length &&
    before.photos.every((photo, at) => photo === now.photos[at]),
);

/** `onOpen` has to stay the same function. */
export function Grid({ photos, captions, onOpen }: { photos: readonly GalleryPhoto[]; captions: boolean; onOpen: Open }) {
  const grid = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState<Room>();
  useLayoutEffect(() => {
    const element = grid.current!;
    const measure = () => {
      const style = getComputedStyle(element);
      const of = (name: string) => parseFloat(style.getPropertyValue(name));
      const next = { width: element.getBoundingClientRect().width, row: of('--row'), beside: of('--beside'), below: of('--below') };
      setRoom((before) => (before && before.width === next.width && before.row === next.row ? before : next));
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(element);
    return () => watch.disconnect();
  }, []);
  return (
    <div ref={grid} role="list" className="gal-grid" aria-label={say('Photos')}>
      {room &&
        inRows(photos, shape, room).map(({ of, height }) => (
          <Rows key={of[0]!.id} photos={of} height={height} captions={captions} onOpen={onOpen} />
        ))}
    </div>
  );
}
