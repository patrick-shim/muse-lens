// Photos that look alike and are not the same file. They are only shown side by side: the
// owner opens one, or says that they are different photos.
import { Button, Empty, Icon, Panel, Tag, count, fileSize } from 'muselens-ui';
import type { SimilarGroup, SimilarPhoto } from '../../../generated/web-v1';
import { changes, useChange, type Pages } from './data';
import { Refused } from '../base/reading';
import { End, Picture } from './parts';

const pixels = (photo: SimilarPhoto) => (photo.width ?? 0) * (photo.height ?? 0);

function Group({ group, again }: { group: SimilarGroup; again: () => Promise<void> }) {
  const { busy, refused, run } = useChange(again);
  const [first, second] = group.photos;
  // They come by size. A mark says something only if one is larger than the others.
  const largest = first && second && pixels(first) > pixels(second) ? first : undefined;
  return (
    <Panel
      className="cln-group"
      title={`비슷한 사진 ${count(group.photos.length + group.more)}장`}
      action={
        <Button
          icon="x"
          disabled={busy}
          onClick={() => void run(() => changes.different(group.photos.map((photo) => photo.id)))}
        >
          서로 다른 사진
        </Button>
      }
    >
      <Refused problem={refused} />
      <ul>
        {group.photos.map((photo) => (
          <li key={photo.id}>
            <a className="cln-picture" href={`/app/gallery?view=all&photo=${photo.id}`}>
              <Picture photo={photo.id} alt={photo.caption ?? '캡션이 없는 사진'} />
              {photo === largest && <span className="cln-mark">가장 큼</span>}
            </a>
            <span className="cln-size">
              {photo.width && photo.height ? `${photo.width} × ${photo.height}` : '크기 모름'}
              <Tag>{fileSize(photo.bytes)}</Tag>
            </span>
            <span className="sui-small sui-muted cln-name">{photo.name}</span>
            <span className="cln-folder">
              <Icon name="folder" />
              {photo.folder || '맨 위 폴더'}
            </span>
          </li>
        ))}
      </ul>
      {group.more > 0 && <p className="sui-small sui-muted">여기에 보이지 않는 사진이 {count(group.more)}장 더 있습니다.</p>}
    </Panel>
  );
}

export function Similar({ list }: { list: Pages<SimilarGroup> }) {
  if (list.rows?.length === 0 && !list.problem)
    return (
      <Empty icon="copy-check" title="비슷한 사진이 없습니다">
        <p>크기나 압축만 다른 사진이 있으면 묶어서 보여 줍니다.</p>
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
