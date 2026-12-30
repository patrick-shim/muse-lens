import { useState } from 'react';
import { Button, Dialog, DragLine, Empty, PageHead, Panel, Photo, PhotoCard, PhotoCards, ProblemNotice, ProgressBar, Segmented, Stat, Tag, count } from '../../../../../ui/src';
import { TRIALS } from '../../../../../ui/src/words/situations';
import { compare, keeping, saves, stopAt, stops } from '../../shared/line';
import type { ChoiceView, TrialView } from '../../shared/view';
import { ask } from '../parts/bridge';
import { useTrial } from '../parts/hooks';
import { inEachLanguage } from '../../../../../ui/src/words/language';
import { say } from '../../shared/words/say';

/** Photos shown on each side of the line until more are asked for. The line itself stays in sight. */
const ABOVE = 8;
const BELOW = 24;
const SIZES = inEachLanguage(() => [
  { value: '500', label: say('500 photos') },
  { value: '1000', label: say('1,000 photos') },
  { value: '3000', label: say('3,000 photos') },
] as const);

/** Where the line for doubtful photos stands, drawn between photos of the owner. */
export function PhotoLine({ choice: { choice, line, busy }, trial, onBack }: { choice: ChoiceView; trial: TrialView | undefined; onBack: () => void }) {
  const [size, setSize] = useState<(typeof SIZES)[number]['value']>('500');
  const [chosen, setChosen] = useState<number>();
  const [above, setAbove] = useState(ABOVE);
  const [below, setBelow] = useState(BELOW);
  const [large, setLarge] = useState<string>();
  const { state, judged = 0, skipped = 0, all, why, stopped } = trial ?? {};
  const photos = useTrial(trial ?? {});
  const looking = state === 'looking';
  const places = stops(photos, line.person, line.now);
  const at = stopAt(places, chosen ?? line.now);
  const next = places[at]!;
  const { lower } = next;
  const { now, added, dropped } = compare(photos, line.now, lower);
  const begin = () => {
    setChosen(undefined);
    ask({ type: 'photo-trial', count: Number(size) });
  };
  const apply = () => {
    // The strictest line is the other choice: only photos that certainly show a person.
    ask(at === 0 ? { type: 'photo-choice', choice: 'person' } : { type: 'photo-choice', choice: 'any_trace', from: lower });
    setChosen(undefined);
  };
  const start = Math.max(0, next.kept - above);
  const grid = (from: number, to: number) => (
    <PhotoCards>
      {photos.slice(from, to).map(({ src, score }) => (
        <PhotoCard key={src} src={src} out={!saves(score, lower)} onOpen={() => setLarge(src)}>
          {!saves(score, lower) ? <Tag>{say('Left out')}</Tag> : score >= line.person ? <Tag tone="ok">{say('Person')}</Tag> : <Tag tone="warn">{say('Unclear')}</Tag>}
          <Button tone="quiet" disabled={stopAt(places, keeping(score, line.person)) === at} onClick={() => setChosen(keeping(score, line.person))}>
            {say('Up to here')}
          </Button>
        </PhotoCard>
      ))}
    </PhotoCards>
  );
  const tools = (
    <>
      <Segmented label={say('Number of photos to look at')} value={size} onChange={setSize} options={SIZES} />
      <Button {...(photos.length ? {} : { tone: 'primary' as const })} icon="scan-search" onClick={begin}>
        {photos.length ? say('Look again') : say('Look at photos')}
      </Button>
    </>
  );
  const problem = why === undefined ? undefined : (TRIALS[why] ?? TRIALS.failed);
  return (
    <main className="settings-page line-page" data-screen="">
      <PageHead
        title={say('How many of the unclear photos should be collected?')}
        lead={say('This computer looks at some of the photos saved on the server again and shows them, those with a clear person first. Saved photos are not deleted or changed.')}
        before={
          <Button tone="quiet" icon="chevron-left" onClick={onBack}>
            {say('Settings')}
          </Button>
        }
      >
        {photos.length > 0 && !looking && tools}
      </PageHead>
      {looking ? (
        <Panel>
          <ProgressBar label={say('Looking at photos')} value={all === undefined ? undefined : judged + skipped} max={all || 1} />
          <div className="line-tools">
            <span className="sui-muted" role="status">
              {all === undefined ? say('Choosing photos on the server.') : say('{done} of {all} photos looked at. You can already move the line.', { all: count(all), done: count(judged + skipped) })}
            </span>
            <Button icon="square" onClick={() => ask({ type: 'photo-trial-stop' })}>
              {say('Stop looking')}
            </Button>
          </div>
        </Panel>
      ) : (
        photos.length === 0 && (
          <Panel>
            <div className="line-tools">{tools}</div>
            <p className="sui-small sui-muted">{say('This can take some minutes. Collecting goes on meanwhile.')}</p>
          </Panel>
        )
      )}
      {problem && (
        <ProblemNotice tone={problem.tone === 'ok' ? 'warn' : problem.tone} words={problem} />
      )}
      {photos.length === 0 ? (
        state === 'ended' &&
        !problem &&
        !stopped && (
          <Empty icon="images" title={say('There are no photos to look at')}>
            <p>{say('Try again once the server has saved photos.')}</p>
          </Empty>
        )
      ) : (
        <>
          <Panel className="line-choice" aria-busy={busy}>
            <DragLine
              label={say('Line for the photos to collect')}
              value={at}
              min={0}
              max={Math.max(1, places.length - 1)}
              text={(index) => say('{photos} collected', { photos: count(places[Math.min(index, places.length - 1)]!.kept) })}
              onChange={(index) => setChosen(places[Math.min(index, places.length - 1)]!.lower)}
            />
            <div className="choice-scale sui-small sui-muted">
              <span>{say('Only clear people')}</span>
              <span>{say('Everything with any trace of one')}</span>
            </div>
            <div className="line-counts">
              <Stat value={say('{photos}', { photos: count(now) })} label={say('Photos collected at present')} />
              <Stat value={dropped ? say('−{photos}', { photos: count(dropped) }) : say('+{photos}', { photos: count(added) })} label={dropped ? say('Fewer with this line') : say('More with this line')} />
              <Stat value={say('{photos}', { photos: count(photos.length - now - added + dropped) })} label={say('Left out with this line')} />
              <Button tone="primary" icon="check" disabled={busy || lower === line.now || (at === 0 && choice === 'person')} onClick={apply}>
                {busy ? say('Changing') : say('Use this line')}
              </Button>
            </div>
          </Panel>
          <p className="line-notes sui-small sui-muted">
            {say('It counts for all computers from the next collection on. To make the choice easier, there are more unclear photos among these, and photos that were dropped lately are shown, too.{skipped}', { skipped: skipped === 0 ? '' : say(' {photos} photos that are gone or did not open were left out.', { photos: count(skipped) }) })}
          </p>
          {start > 0 && <Button onClick={() => setAbove(above + BELOW)}>{say('Show clearer photos')}</Button>}
          {grid(start, next.kept)}
          <div className="line-here" role="separator">
            {say('This is the line. The photos below are not collected')}
          </div>
          {grid(next.kept, next.kept + below)}
          {next.kept + below < photos.length && <Button onClick={() => setBelow(below + BELOW)}>{say('Show less clear photos')}</Button>}
        </>
      )}
      <Dialog open={large !== undefined} title={say('Photos')} onClose={() => setLarge(undefined)}>
        {large && <Photo whole className="line-large" src={large} alt={say('Enlarged photo')} />}
      </Dialog>
    </main>
  );
}
