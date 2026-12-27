import { useState } from 'react';
import { Empty, Page, PageHead, Panel, Segmented, Status, count, date } from '../../../../scrapper-ui/src';
import type { AppView } from '../shared/view';

const clock = new Intl.DateTimeFormat('ko-KR', { hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23' });

export function History({ view }: { view: AppView }) {
  const [which, setWhich] = useState<'all' | 'problems'>('all');
  const problems = view.history.filter((entry) => entry.tone !== 'ok');
  const days = new Map<string, AppView['history']>();
  for (const entry of which === 'all' ? view.history : problems) {
    const day = date(new Date(entry.at));
    days.set(day, [...(days.get(day) ?? []), entry]);
  }
  return (
    <Page>
      <PageHead title="기록" lead="이 컴퓨터에서 있었던 일입니다.">
        <Segmented
          label="보여 줄 기록"
          value={which}
          onChange={setWhich}
          options={[
            { value: 'all', label: '모두' },
            { value: 'problems', label: `문제만 ${problems.length}` },
          ]}
        />
      </PageHead>
      {which === 'all' && <Skipped facts={view.engine.facts} />}
      {days.size === 0 && (
        <Panel>
          <Empty icon="history" title={which === 'all' ? '아직 기록이 없습니다' : '문제가 없었습니다'} />
        </Panel>
      )}
      {[...days].map(([day, entries]) => (
        <Panel key={day} title={day}>
          <ol className="history">
            {entries.map((entry, index) => (
              <li key={`${entry.at}-${index}`}>
                <time dateTime={new Date(entry.at).toISOString()}>{clock.format(entry.at)}</time>
                <Status tone={entry.tone}>{entry.text}</Status>
              </li>
            ))}
          </ol>
        </Panel>
      ))}
    </Page>
  );
}

/** The posts that the last run left out, with the reason. */
function Skipped({ facts }: { facts: AppView['engine']['facts'] }) {
  if (!facts || facts.skipped.count === 0) return null;
  const { count: all, posts } = facts.skipped;
  return (
    <Panel title={`이번에 건너뛴 포스트 ${count(all)}개`}>
      <ul className="skipped">
        {posts.map(({ post, reason }) => (
          <li key={post}>
            <span>{reason}</span>
            <code>{post}</code>
          </li>
        ))}
        {all > posts.length && <li className="sui-muted">그 밖에 {count(all - posts.length)}개</li>}
      </ul>
    </Panel>
  );
}
