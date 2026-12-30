import { useState } from 'react';
import { historyDays, problemsOf } from '../../shared/history';
import { Button, Empty, Icon, Page, PageHead, Panel, Segmented, Status, count, date, ProblemNotice, requestProblem } from '../../../../../ui/src';
import type { AppView } from '../../shared/view';
import { useAgain } from '../parts/hooks';
import { inEachLanguage, locale } from '../../../../../ui/src/words/language';
import { say } from '../../shared/words/say';

type Entry = AppView['history'][number];
const clock = inEachLanguage(() => new Intl.DateTimeFormat(locale(), { hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23' }));

export function History({ view }: { view: AppView }) {
  const [which, setWhich] = useState<'all' | 'problems'>('all');
  const problems = problemsOf(view.history);
  const days = historyDays(which === 'all' ? view.history : problems, (at) => date(new Date(at)));
  return (
    <Page>
      <PageHead title={say('History')} lead={say('What happened on this computer.')}>
        <Segmented
          label={say('Records to show')}
          value={which}
          onChange={setWhich}
          options={[
            { value: 'all', label: say('Everything') },
            { value: 'problems', label: say('Only problems {count}', { count: problems.length }) },
          ]}
        />
      </PageHead>
      {which === 'all' && <Skipped view={view} />}
      {days.length === 0 && (
        <Panel>
          <Empty icon="history" title={which === 'all' ? say('There are no records yet') : say('There were no problems')} />
        </Panel>
      )}
      {days.map(({ day, parts }) => (
        <Panel key={day} title={day}>
          <ol className="history">
            {parts.map((part, index) => ('line' in part ? <Line key={index} entry={part.line} /> : <Usual key={index} lines={part.usual} />))}
          </ol>
        </Panel>
      ))}
    </Page>
  );
}

function Line({ entry: { at, tone, text } }: { entry: Entry }) {
  return (
    <li data-tone={tone}>
      <time dateTime={new Date(at).toISOString()}>{clock.format(at)}</time>
      <Status tone={tone}>{text}</Status>
    </li>
  );
}

/** What went as it always does takes one line, until somebody wants to read it. */
function Usual({ lines }: { lines: Entry[] }) {
  return (
    <li>
      <details>
        <summary>
          <time>{clock.format(lines.at(-1)!.at)}</time> {say('Collected without problems, records: {count}', { count: count(lines.length) })}
          <Icon name="chevron-down" />
        </summary>
        <ol className="history">
          {lines.map((entry, index) => (
            <Line key={index} entry={entry} />
          ))}
        </ol>
      </details>
    </li>
  );
}

/** The posts that the last run left out, with the reason. */
function Skipped({ view: { engine, run, directory } }: { view: AppView }) {
  const { facts } = engine;
  const known = directory?.find(({ username }) => username === run.profile);
  const { asked, again } = useAgain(known?.id);
  if (!facts || facts.skipped.count === 0) return null;
  const { count: all, posts } = facts.skipped;
  const words = typeof asked === 'object' && requestProblem(asked.problem);
  return (
    <Panel
      title={say('Posts skipped this time: {posts}', { posts: count(all) })}
      action={
        known && (
          <Button icon="rotate-ccw" disabled={asked === 'asking' || asked === 'done'} onClick={() => void again()}>
            {asked === 'done' ? say('They are collected again next time') : say('Collect again')}
          </Button>
        )
      }
    >
      {words && (
        <ProblemNotice words={words} />
      )}
      <ul className="skipped">
        {posts.map(({ post, reason }) => (
          <li key={post}>
            <span>{reason}</span>
            <code>{post}</code>
          </li>
        ))}
        {all > posts.length && <li className="sui-muted">{say('{posts} others', { posts: count(all - posts.length) })}</li>}
      </ul>
    </Panel>
  );
}
