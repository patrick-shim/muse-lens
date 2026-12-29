// Photos of which the archive holds the same file more than once. The owner chooses which
// one stays, and is asked once more before any file moves.
import { useState } from 'react';
import { Button, Dialog, Empty, Icon, Panel, Tag, count, fileSize, type IconName } from 'muselens-ui';
import type { PhotoCopy, SamePhoto } from '../../../generated/web-v1';
import { changes, useChange, type Pages } from './data';
import { Refused } from '../base/reading';
import { End, MoveProblem, Picture } from './parts';

const AFTER: readonly { icon: IconName; title: string; text: string }[] = [
  { icon: 'images', title: '사진은 한 장만 남습니다', text: '캡션과 포스트 연결은 그대로입니다' },
  { icon: 'trash-2', title: '나머지는 휴지통으로 갑니다', text: '휴지통에서 언제든 되돌릴 수 있습니다' },
  { icon: 'history', title: '원래 이름과 자리가 남습니다', text: '되돌리면 있던 폴더로 돌아갑니다' },
];
const isMoving = (photo: SamePhoto) => photo.copies.some((copy) => copy.moving);

function Copy({ photo, copy, kept, onKeep }: { photo: SamePhoto; copy: PhotoCopy; kept: boolean; onKeep: () => void }) {
  return (
    <li className="cln-copy" data-kept={kept ? '' : undefined}>
      <label>
        <input
          type="radio"
          className="sui-sr"
          name={`keep-${photo.id}`}
          checked={kept}
          disabled={copy.moving}
          onChange={onKeep}
        />
        <span className="cln-picture">
          <Picture photo={photo.id} alt={photo.caption ?? '캡션이 없는 사진'} large />
          <span className="cln-mark" data-kept={kept ? '' : undefined}>
            {kept && <Icon name="check" />}
            {copy.moving ? '옮기는 중' : kept ? '남길 사진' : '같은 사진'}
          </span>
        </span>
        <b>{copy.name}</b>
        <span className="cln-folder">
          <Icon name="folder" />
          {copy.folder || '맨 위 폴더'}
        </span>
        <span className="sui-small sui-muted">
          {[copy.standard_name && '표준 이름', copy.usernames.length > 0 && `${copy.usernames.join(', ')} 저장 폴더`]
            .filter(Boolean)
            .join(', ')}
        </span>
      </label>
      <MoveProblem code={copy.problem} />
    </li>
  );
}

function Choice({ photo, again, onDone }: { photo: SamePhoto; again: () => Promise<void>; onDone: () => void }) {
  const staying = photo.copies.filter((copy) => !copy.moving);
  const [chosen, setChosen] = useState<number>();
  /** What is asked about. A file that arrives or goes meanwhile does not change the question. */
  const [asked, setAsked] = useState<{ keep: PhotoCopy; leaving: PhotoCopy[] }>();
  const { busy, refused, run } = useChange(again);
  const keep = staying.find((copy) => copy.place === chosen) ?? staying[0];
  const leaving = staying.filter((copy) => copy !== keep);
  const send = async (decision: () => Promise<unknown>) => {
    const done = await run(decision);
    setAsked(undefined);
    if (done) onDone();
  };
  return (
    <>
      <Panel className="cln-choice">
        <Refused problem={refused} />
        <ul className="cln-copies" role="radiogroup" aria-label="남길 사진 고르기">
          {photo.copies.map((copy) => (
            <Copy key={copy.place} photo={photo} copy={copy} kept={copy === keep} onKeep={() => setChosen(copy.place)} />
          ))}
        </ul>
        <div className="cln-actions">
          <Tag tone="ok">
            <Icon name="shield-check" />
            내용이 완전히 같음
          </Tag>
          <span className="sui-small sui-muted">
            {photo.width && photo.height ? `${photo.width} × ${photo.height}, ` : ''}
            {fileSize(photo.bytes)}
          </span>
          <div>
            <Button
              icon="layers-2"
              disabled={busy || leaving.length === 0}
              onClick={() => void send(() => changes.keepAll(photo.id, staying.map((copy) => copy.place)))}
            >
              모두 그대로 두기
            </Button>
            <Button tone="primary" icon="check" disabled={busy || leaving.length === 0} onClick={() => keep && setAsked({ keep, leaving })}>
              고른 것만 남기기
            </Button>
          </div>
        </div>
      </Panel>
      <Dialog
        open={Boolean(asked)}
        title={`파일 ${count(asked?.leaving.length ?? 0)}개를 휴지통으로 옮길까요?`}
        onClose={() => !busy && setAsked(undefined)}
        footer={
          <>
            <Button disabled={busy} onClick={() => setAsked(undefined)}>
              취소
            </Button>
            <Button
              tone="primary"
              icon="trash-2"
              disabled={busy}
              onClick={() =>
                asked && void send(() => changes.keepOne(photo.id, asked.keep.place, asked.leaving.map((copy) => copy.place)))
              }
            >
              휴지통으로 옮기기
            </Button>
          </>
        }
      >
        <ul className="cln-files">
          {asked?.leaving.map((copy) => (
            <li key={copy.place}>
              <Icon name="trash-2" />
              <span>
                <b>{copy.name}</b>
                <span className="sui-small sui-muted">{copy.folder}</span>
              </span>
            </li>
          ))}
          {asked && (
            <li data-kept="">
              <Icon name="check" />
              <span>
                <b>{asked.keep.name}</b>
                <span className="sui-small sui-muted">{asked.keep.folder}, 그대로 남습니다</span>
              </span>
            </li>
          )}
        </ul>
        <p>휴지통에서 언제든 되돌릴 수 있습니다.</p>
      </Dialog>
    </>
  );
}

export function Same({ list }: { list: Pages<SamePhoto> }) {
  // The place in the list stays when the photo leaves it.
  const [chosen, setChosen] = useState({ id: 0, at: 0 });
  const photos = list.rows ?? [];
  const photo = photos.find((one) => one.id === chosen.id) ?? photos[Math.min(chosen.at, photos.length - 1)];
  const next = () => {
    const at = photos.findIndex((one) => one === photo);
    const following = [...photos.slice(at + 1), ...photos.slice(0, at)].find((one) => !isMoving(one));
    if (following) setChosen({ id: following.id, at: photos.indexOf(following) });
  };
  if (list.rows?.length === 0 && !list.problem)
    return (
      <Empty icon="copy-check" title="똑같은 사진이 없습니다">
        <p>같은 파일이 두 곳에 생기면 여기에 보입니다.</p>
      </Empty>
    );
  if (!list.rows && list.problem) return <End list={list} />;
  return (
    <div className="cln-same">
      <div className="cln-list">
        <ul aria-label="똑같은 사진">
          {photos.map((one, at) => (
            <li key={one.id}>
              <button
                type="button"
                aria-current={one === photo ? 'true' : undefined}
                onClick={() => setChosen({ id: one.id, at })}
              >
                <span className="cln-stack">
                  <Picture photo={one.id} alt="" />
                </span>
                <span>
                  <b>{count(one.copies.length)}곳</b>
                  {isMoving(one) && <span className="sui-small sui-muted">옮기는 중</span>}
                </span>
              </button>
            </li>
          ))}
        </ul>
        <End list={list} height={320} />
      </div>
      {photo && <Choice key={photo.id} photo={photo} again={list.again} onDone={next} />}
      {photo && (
        <Panel className="cln-after" title="하나만 남기면">
          <ul>
            {AFTER.map(({ icon, title, text }) => (
              <li key={title}>
                <Icon name={icon} />
                <span>
                  <b>{title}</b>
                  <span className="sui-small sui-muted">{text}</span>
                </span>
              </li>
            ))}
          </ul>
        </Panel>
      )}
    </div>
  );
}
