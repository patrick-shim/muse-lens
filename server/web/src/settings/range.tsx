// Which posts are collected. What is typed is saved together, as one new version.
import { useEffect, useState } from 'react';
import { Button, Dialog, Panel, Segmented, Select, SettingRow, Skeleton, Tag, TextField, ago, count, date } from 'muselens-ui';
import type { Configuration, ConfigurationRevision } from '../../../generated/web-v1';
import { NotRead, Refused } from '../base/reading';
import { say } from '../words/say';
import { Finer } from './parts';
import { rulesOf, type Rules, type RulesNow } from './rules';

/** Zero is no limit. */
const POSTS = [0, 50, 200, 1000];
const TRIES = [0, 1, 2, 3, 5];
const withOwn = (offered: readonly number[], own: number) => (offered.includes(own) ? offered : [...offered, own].sort((a, b) => a - b));
/** A day of the calendar, whatever the time zone. */
const day = (text: string) => date(new Date(`${text}T00:00`));

export function rangeWords({ selection: { date_from, date_to }, run }: Rules) {
  const days = date_from && date_to
    ? say('{from} to {to}', { from: day(date_from), to: day(date_to) })
    : date_from
      ? say('From {day} on', { day: day(date_from) })
      : date_to
        ? say('Until {day}', { day: day(date_to) })
        : say('All dates');
  return run.scan_post_limit ? say('{days}, newest {posts} posts', { days, posts: count(run.scan_post_limit) }) : days;
}

function Form({ facts, now }: { facts: Configuration; now: RulesNow }) {
  const held = rulesOf(facts);
  const [part, setPart] = useState<Rules>(held);
  const key = JSON.stringify([held.selection, held.run.scan_post_limit, held.retries.download, held.publication]);
  // Another version is in use, by this page or another window.
  useEffect(() => setPart(held), [key]);
  const { date_from, date_to } = part.selection;
  const wrong = Boolean(date_from && date_to && date_from > date_to);
  const changed = JSON.stringify([part.selection, part.run.scan_post_limit, part.retries.download, part.publication]) !== key;
  const zones = Intl.supportedValuesOf('timeZone');
  const zone = part.publication.calendar_timezone;
  const set = <G extends keyof Rules>(group: G, change: Partial<Rules[G]>) => setPart((before) => ({ ...before, [group]: { ...before[group], ...change } }));
  return (
    <Panel title={say('Posts to collect')}>
      <p className="sui-muted">{say('These count for every profile, from the next collection on.')}</p>
      <SettingRow title={say('First day')} note={say('Older posts are left out. Empty means from the first post on.')}>
        <TextField label={say('First day')} hideLabel type="date" value={date_from ?? ''} onChange={(event) => set('selection', { date_from: event.target.value || null })} />
      </SettingRow>
      <SettingRow title={say('Last day')} note={say('Newer posts are left out. Empty means up to today.')}>
        <TextField
          label={say('Last day')}
          hideLabel
          type="date"
          value={date_to ?? ''}
          {...(wrong && { problem: say('It is before the first day') })}
          onChange={(event) => set('selection', { date_to: event.target.value || null })}
        />
      </SettingRow>
      <SettingRow title={say('Newest posts of each profile')} note={say('A small number is good for trying out. Everything means the whole profile.')}>
        <Segmented
          label={say('Newest posts of each profile')}
          value={String(part.run.scan_post_limit)}
          onChange={(value) => set('run', { scan_post_limit: Number(value) })}
          options={withOwn(POSTS, held.run.scan_post_limit).map((value) => ({ value: String(value), label: value ? count(value) : say('All') }))}
        />
      </SettingRow>
      <Finer>
        <SettingRow title={say('Tries for a photo that does not load')} note={say('After that the post is left for the next collection.')}>
          <Segmented
            label={say('Tries for a photo that does not load')}
            value={String(part.retries.download)}
            onChange={(value) => set('retries', { download: Number(value) })}
            options={withOwn(TRIES, held.retries.download).map((value) => ({ value: String(value), label: value ? String(value) : say('None') }))}
          />
        </SettingRow>
        <SettingRow title={say('Time zone of the dates')} note={say('The day in the name of a photo is counted in it.')}>
          <Select
            label={say('Time zone of the dates')}
            hideLabel
            value={zone}
            onChange={(calendar_timezone) => set('publication', { calendar_timezone })}
            options={(zones.includes(zone) ? zones : [zone, ...zones]).map((value) => ({ value, label: value.replaceAll('_', ' ') }))}
          />
        </SettingRow>
      </Finer>
      <div className="set-save" data-changed={changed ? '' : undefined}>
        <p className="sui-small sui-muted" role="status">
          {changed ? say('Not saved yet') : say('Saved')}
        </p>
        {changed && <Button onClick={() => setPart(held)}>{say('Undo')}</Button>}
        <Button tone="primary" disabled={!changed || wrong || now.busy} onClick={() => void now.save(part, rangeWords(part))}>
          {say('Save')}
        </Button>
      </div>
    </Panel>
  );
}

const FEW = 5;
function Versions({ facts, now }: { facts: Configuration; now: RulesNow }) {
  const [all, setAll] = useState(false);
  const [asked, setAsked] = useState<ConfigurationRevision>();
  const revisions = [...facts.revisions].sort((a, b) => b.revision_no - a.revision_no);
  if (revisions.length === 0) return null;
  const shown = all ? revisions : revisions.slice(0, FEW);
  return (
    <Panel title={say('Earlier versions')}>
      <p className="sui-muted">{say('Every change is kept. A version covers these rules and which photos are saved.')}</p>
      <ul className="web-list" aria-label={say('Earlier versions')}>
        {shown.map((one) => (
          <li key={one.id}>
            <div>
              <b>{say('Version {number}', { number: one.revision_no })}</b>
              <span className="sui-small sui-muted">
                {say('{rules}. Made {when} by {who}.', { rules: rangeWords(rulesOf(one)), when: ago(new Date(one.created_at)), who: one.created_by })}
              </span>
            </div>
            {one.active ? (
              <Tag tone="ok">{say('In use')}</Tag>
            ) : (
              <Button tone="quiet" disabled={now.busy} onClick={() => setAsked(one)}>
                {say('Use again')}
              </Button>
            )}
          </li>
        ))}
      </ul>
      {revisions.length > shown.length && <Button onClick={() => setAll(true)}>{say('Show all {count}', { count: count(revisions.length) })}</Button>}
      <Dialog
        open={asked !== undefined}
        title={say('Use version {number} again?', { number: asked?.revision_no ?? '' })}
        onClose={() => setAsked(undefined)}
        footer={
          <>
            <Button onClick={() => setAsked(undefined)}>{say('Cancel')}</Button>
            <Button
              tone="primary"
              onClick={() => {
                if (asked) void now.use(asked);
                setAsked(undefined);
              }}
            >
              {say('Use it')}
            </Button>
          </>
        }
      >
        {asked && <p>{rangeWords(rulesOf(asked))}</p>}
        <p className="sui-muted">{say('Collections that have begun keep the rules they began with.')}</p>
      </Dialog>
    </Panel>
  );
}

export function RangeView({ now }: { now: RulesNow }) {
  const { facts, problem, refused, read } = now;
  if (!facts) return problem ? <NotRead problem={problem} again={read} /> : <Skeleton height={320} />;
  return (
    <>
      <Refused problem={refused} />
      <Form facts={facts} now={now} />
      <Versions facts={facts} now={now} />
    </>
  );
}
