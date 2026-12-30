// Photos that look alike and are not the same file. They are only shown side by side: the
// owner opens one, or says that they are different photos.
import { Button, Empty, Icon, Panel, Tag, fileSize } from 'muselens-ui';
import type { SimilarGroup, SimilarPhoto } from '../../../generated/web-v1';
import { Link } from '../base/link';
import { address } from '../base/place';
import { SCREENS } from '../frame/screens';
import { changes, useChange, type Pages } from './data';
import { Refused } from '../base/reading';
import { End, Picture } from './parts';
import { say } from '../words/say';

const pixels = (photo: SimilarPhoto) => (photo.width ?? 0) * (photo.height ?? 0);

function Group({ group, again }: { group: SimilarGroup; again: () => Promise<void> }) {
  const { busy, refused, run } = useChange(again);
  const [first, second] = group.photos;
  // They come by size. A mark says something only if one is larger than the others.
  const largest = first && second && pixels(first) > pixels(second) ? first : undefined;
  return (
    <Panel
      className="cln-group"
      title={say('{count} similar photo|{count} similar photos', { count: group.photos.length + group.more })}
      action={
        <Button
          icon="x"
          disabled={busy}
          onClick={() => void run(() => changes.different(group.photos.map((photo) => photo.id)))}
        >
          {say('They are different')}
        </Button>
      }
    >
      <Refused problem={refused} />
      <ul>
        {group.photos.map((photo) => (
          <li key={photo.id}>
            <Link className="cln-picture" href={address(SCREENS.gallery.path, { view: 'all', photo: String(photo.id) })}>
              <Picture photo={photo.id} alt={photo.caption ?? say('Photo without a caption')} />
              {photo === largest && <span className="cln-mark">{say('Largest')}</span>}
            </Link>
            <span className="cln-size">
              {photo.width && photo.height ? `${photo.width} × ${photo.height}` : say('Size not known')}
              <Tag>{fileSize(photo.bytes)}</Tag>
            </span>
            <span className="sui-small sui-muted cln-name">{photo.name}</span>
            <span className="cln-folder">
              <Icon name="folder" />
              {photo.folder || say('Top folder')}
            </span>
          </li>
        ))}
      </ul>
      {group.more > 0 && <p className="sui-small sui-muted">{say('{count} more photo is not shown here.|{count} more photos are not shown here.', { count: group.more })}</p>}
    </Panel>
  );
}

export function Similar({ list }: { list: Pages<SimilarGroup> }) {
  if (list.rows?.length === 0 && !list.problem)
    return (
      <Empty icon="copy-check" title={say('No similar photos')}>
        <p>{say('Photos that differ only in size or compression are shown together.')}</p>
      </Empty>
    );
  return (
    <div className="cln-groups">
      {list.rows?.map((group) => (
        <Group key={group.photos.map((photo) => photo.id).join('-')} group={group} again={list.again} />
      ))}
      <End list={list} height={320} />
    </div>
  );
}
