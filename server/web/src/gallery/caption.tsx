// The captions of one photo: the one that counts, a new one to answer, and the earlier ones.
import { useId } from 'react';
import { Button, Icon, Notice, Tag, TextArea, ago, count, requestProblem, unwritten } from 'muselens-ui';
import type { PhotoCaption } from '../../../generated/web-v1';
import { difference, useCaption, useLength, type Shown } from './writing';

const BY = { owner: '직접 씀', model: 'AI가 씀', import: '예전 캡션' } as const;

function Written({ caption }: { caption: PhotoCaption }) {
  return (
    <span className="gal-written" title={caption.model ?? undefined}>
      {ago(new Date(caption.at))}
    </span>
  );
}

/** Whether all of the text counts when a model is trained with it. It only informs. */
function Length({ text }: { text: string }) {
  const length = useLength(text);
  if (!length) return null;
  const { tokens, most } = length;
  const long = tokens !== undefined && tokens !== null && tokens > most;
  return (
    <p className={`gal-length sui-small ${long ? '' : 'sui-muted'}`} data-long={long ? '' : undefined} role="status">
      {tokens === undefined || tokens === null
        ? '영어가 아닌 글자가 있어 글의 길이를 셀 수 없습니다. 저장은 됩니다.'
        : long
          ? `글의 길이 ${count(tokens)} / ${count(most)}. AI를 가르칠 때 넘는 부분은 쓰이지 않을 수 있습니다. 저장은 됩니다.`
          : `글의 길이 ${count(tokens)} / ${count(most)}`}
    </p>
  );
}

export function Captions({
  photo,
  editing,
  onEditing,
  onChanged,
  readAgain,
}: Shown) {
  const { busy, problem, text, area, type, write, choose, save, cancel } = useCaption({ photo, editing, onEditing, onChanged, readAgain });
  const current = photo.caption;
  const label = useId();
  const words = problem && requestProblem(problem.code);
  const gone = photo.places.length === 0;

  return (
    <section className="gal-captions" aria-labelledby={label}>
      <div className="gal-line">
        <h2 id={label}>캡션</h2>
        {current && <Tag>{BY[current.by]}</Tag>}
        {current && <Written caption={current} />}
      </div>
      {words && (
        <Notice tone="warn" title={words.title}>
          {words.youCan ?? words.doing}
        </Notice>
      )}
      <p className="gal-caption" data-none={current ? undefined : ''}>
        {current?.text ?? '캡션이 없습니다'}
      </p>
      {editing ? (
        <form
          className="gal-edit"
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          <TextArea
            ref={area}
            label="새로 쓰는 캡션"
            rows={5}
            value={text}
            readOnly={busy}
            onChange={(event) => type(event.target.value)}
          />
          <Length text={text} />
          <div className="gal-actions">
            <Button type="submit" tone="primary" icon="check" disabled={busy || !text.trim() || text.trim() === current?.text}>
              저장
            </Button>
            <Button onClick={cancel}>취소</Button>
          </div>
        </form>
      ) : (
        <div className="gal-actions">
          <Button icon="pencil" onClick={() => onEditing(true)}>
            {current ? '직접 수정' : '직접 쓰기'}
          </Button>
          {!photo.request && !gone && (
            <Button icon="refresh-cw" disabled={busy} onClick={() => void write(true)}>
              {current ? '다시 쓰기' : 'AI에게 부탁하기'}
            </Button>
          )}
        </div>
      )}
      {photo.unwritten && (
        <p className="sui-small sui-muted">
          {unwritten(photo.unwritten.reason)}.{' '}
          {photo.unwritten.reason === 'no_person'
            ? '그래도 필요하면 AI에게 부탁할 수 있습니다.'
            : `${count(Math.max(1, photo.unwritten.tries))}번 해 보았고, 캡션을 쓰는 앱이 다시 해 봅니다.`}
        </p>
      )}
      {photo.request && (
        <div className="gal-request" role="status">
          <Icon name="sparkles" />
          <span>
            {photo.request === 'writing'
              ? 'AI가 새 캡션을 쓰고 있습니다.'
              : '새 캡션을 기다립니다. 캡션을 쓰는 앱이 켜져 있으면 먼저 씁니다.'}
          </span>
          {photo.request === 'waiting' && (
            <Button tone="quiet" disabled={busy} onClick={() => void write(false)}>
              취소
            </Button>
          )}
        </div>
      )}
      {photo.offered && current && (
        <section className="gal-offered" aria-label="새 캡션">
          <div className="gal-line">
            <Icon name="sparkles" />
            <h3>새 캡션</h3>
            <Written caption={photo.offered} />
          </div>
          <p>
            {difference(current.text, photo.offered.text).map((piece, index) =>
              piece.fresh ? <mark key={index}>{piece.text}</mark> : piece.text,
            )}
          </p>
          <div className="gal-actions">
            <Button tone="primary" icon="check" disabled={busy} onClick={() => void choose(photo.offered!)}>
              새 캡션으로 바꾸기
            </Button>
            <Button disabled={busy} onClick={() => void choose(current)}>
              지금 캡션 유지
            </Button>
          </div>
        </section>
      )}
      {photo.earlier.length > 0 && (
        <details className="gal-earlier">
          <summary>
            <Icon name="history" />
            이전 캡션 {count(photo.earlier.length)}개
          </summary>
          <ul>
            {photo.earlier.map((caption) => (
              <li key={caption.id}>
                <div className="gal-line">
                  <Tag>{BY[caption.by]}</Tag>
                  <Written caption={caption} />
                </div>
                <p>{caption.text}</p>
                <Button icon="rotate-ccw" disabled={busy} onClick={() => void choose(caption)}>
                  이 캡션 쓰기
                </Button>
              </li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );
}
