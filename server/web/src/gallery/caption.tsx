// The captions of one photo: the one that counts, a new one to answer, and the earlier ones.
import { useId } from 'react';
import { Button, Icon, Notice, Tag, TextArea, ago, count, inEachLanguage, requestProblem, unwritten } from 'muselens-ui';
import type { PhotoCaption } from '../../../generated/web-v1';
import { difference, useCaption, useLength, type Shown } from './writing';
import { say } from '../words/say';

const BY = inEachLanguage(() => ({ owner: say('Yours'), model: say('By AI'), import: say('Imported') }));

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
        ? say('It has letters that are not English, so its length cannot be counted. You can save it.')
        : long
          ? say('Length {length} of {most}. When an AI is trained with it, what is over may not count. You can save it.', { length: count(tokens), most: count(most) })
          : say('Length {length} of {most}', { length: count(tokens), most: count(most) })}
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
        <h2 id={label}>{say('Caption')}</h2>
        {current && <Tag>{BY[current.by]}</Tag>}
        {current && <Written caption={current} />}
      </div>
      {words && (
        <Notice tone="warn" title={words.title}>
          {words.youCan ?? words.doing}
        </Notice>
      )}
      <p className="gal-caption" data-none={current ? undefined : ''}>
        {current?.text ?? say('No caption')}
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
            label={say('Caption being written')}
            rows={5}
            value={text}
            readOnly={busy}
            onChange={(event) => type(event.target.value)}
          />
          <Length text={text} />
          <div className="gal-actions">
            <Button type="submit" tone="primary" icon="check" disabled={busy || !text.trim() || text.trim() === current?.text}>
              {say('Save')}
            </Button>
            <Button onClick={cancel}>{say('Cancel')}</Button>
          </div>
        </form>
      ) : (
        <div className="gal-actions">
          <Button icon="pencil" onClick={() => onEditing(true)}>
            {current ? say('Edit') : say('Write one')}
          </Button>
          {!photo.request && !gone && (
            <Button icon="refresh-cw" disabled={busy} onClick={() => void write(true)}>
              {current ? say('Write again') : say('Ask the AI')}
            </Button>
          )}
        </div>
      )}
      {photo.unwritten && (
        <p className="sui-small sui-muted">
          {unwritten(photo.unwritten.reason)}.{' '}
          {photo.unwritten.reason === 'no_person'
            ? say('If you want one anyway, ask the AI.')
            : say('Tried {count} time. The app that writes captions tries again.|Tried {count} times. The app that writes captions tries again.', { count: Math.max(1, photo.unwritten.tries) })}
        </p>
      )}
      {photo.request && (
        <div className="gal-request" role="status">
          <Icon name="sparkles" />
          <span>
            {photo.request === 'writing'
              ? say('The AI is writing a new caption.')
              : say('Waiting for a new caption. An app that writes captions does this one first.')}
          </span>
          {photo.request === 'waiting' && (
            <Button tone="quiet" disabled={busy} onClick={() => void write(false)}>
              {say('Cancel')}
            </Button>
          )}
        </div>
      )}
      {photo.offered && current && (
        <section className="gal-offered" aria-label={say('New caption')}>
          <div className="gal-line">
            <Icon name="sparkles" />
            <h3>{say('New caption')}</h3>
            <Written caption={photo.offered} />
          </div>
          <p>
            {difference(current.text, photo.offered.text).map((piece, index) =>
              piece.fresh ? <mark key={index}>{piece.text}</mark> : piece.text,
            )}
          </p>
          <div className="gal-actions">
            <Button tone="primary" icon="check" disabled={busy} onClick={() => void choose(photo.offered!)}>
              {say('Use the new one')}
            </Button>
            <Button disabled={busy} onClick={() => void choose(current)}>
              {say('Keep the current one')}
            </Button>
          </div>
        </section>
      )}
      {photo.earlier.length > 0 && (
        <details className="gal-earlier">
          <summary>
            <Icon name="history" />
            {say('{count} earlier caption|{count} earlier captions', { count: photo.earlier.length })}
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
                  {say('Use this one')}
                </Button>
              </li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );
}
