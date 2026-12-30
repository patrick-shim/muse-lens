// Who changed what, in the words of the screens where it is changed.
import { useState } from 'react';
import { Empty, Icon, Panel, Segmented, Skeleton, inEachLanguage, shortDate, until, type IconName } from 'muselens-ui';
import type { AuditRecord } from '../../../generated/web-v1';
import { NotRead } from '../base/reading';
import { say } from '../words/say';
import { useChanges } from './data';

type Kind = 'profile' | 'job' | 'agent' | 'configuration' | 'session';
const KINDS: Readonly<Record<Kind, { label: string; icon: IconName }>> = inEachLanguage(() => ({
  profile: { label: say('Profiles'), icon: 'users' },
  job: { label: say('Collections'), icon: 'list-checks' },
  agent: { label: say('Computers'), icon: 'monitor' },
  configuration: { label: say('Settings'), icon: 'settings-2' },
  session: { label: say('Sign-ins'), icon: 'lock' },
}));
/** The records have names of their own for what belongs together. */
const SAME: Readonly<Record<string, Kind>> = { campaign: 'job', password: 'session', server_archive: 'configuration' };
const ACTIONS: Readonly<Record<string, string>> = inEachLanguage(() => ({
  'profile.create': say('Added'),
  'profile.reregister': say('Added again'),
  'profile.update': say('Name or folder changed'),
  'profile.pause': say('Turned off'),
  'profile.resume': say('Turned on'),
  'profile.archive': say('Removed from collecting'),
  'profile.restore': say('Put back'),
  'profile.priority': say('Priority changed'),
  'profile.delete': say('Deleted from the list of removed profiles'),
  'profile.ask_again': say('Skipped posts asked for again'),
  'profile.want_photo': say('A missing photo asked for again'),
  'profile.want_larger': say('A larger photo asked for'),
  'profile.respell': say('Folder name written in the usual way'),
  'job.cancel_request': say('A collection was ended'),
  'job.cancel': say('A collection was taken out of the line'),
  'job.take_over': say('Taken over by another computer'),
  'campaign.create': say('A collection was started'),
  'campaign.skip_unfinished_profiles': say('Profiles that were still in line were left out'),
  'agent.accept': say('Connected'),
  'agent.enroll': say('Connected with a code'),
  'agent.enrollment_code.create': say('A code for connecting was made'),
  'agent.decline': say('Declined'),
  'agent.revoke': say('Disconnected'),
  'agent.rename': say('Renamed'),
  'agent.order': say('Told what to do'),
  'configuration.create': say('A new version of the rules was made'),
  'configuration.activate': say('Another version of the rules is in use'),
  'configuration.save_sure': say('Only photos with a person are saved'),
  'configuration.save_uncertain': say('Photos with any trace of a person are saved'),
  'server_archive.register': say('A place for photos was registered'),
  'password.change': say('The password was changed'),
  'session.login': say('Signed in'),
  'session.logout': say('Signed out'),
}));

const kindOf = ({ action }: AuditRecord): Kind => {
  const [start = ''] = action.split('.');
  return SAME[start] ?? (Object.hasOwn(KINDS, start) ? (start as Kind) : 'configuration');
};

function days(events: readonly AuditRecord[], now: Date) {
  const found = new Map<string, AuditRecord[]>();
  for (const event of events) {
    const day = shortDate(new Date(event.created_at), now);
    found.set(day, [...(found.get(day) ?? []), event]);
  }
  return [...found];
}
const clock = (at: string) => {
  const when = new Date(at);
  // Told from its own day it is the time alone.
  return until(when, when);
};

export function ChangesView({ now }: { now: Date }) {
  const { events, problem, read } = useChanges();
  const [kind, setKind] = useState<Kind | ''>('');
  if (!events) return problem ? <NotRead problem={problem} again={read} /> : <Skeleton height={240} />;
  const shown = events.filter((event) => !kind || kindOf(event) === kind);
  return (
    <>
      <NotRead problem={problem} again={read} />
      <div>
        <Segmented<Kind | ''>
          label={say('Show')}
          value={kind}
          onChange={setKind}
          options={[{ value: '', label: say('All') }, ...(Object.keys(KINDS) as Kind[]).map((value) => ({ value, label: KINDS[value].label }))]}
        />
      </div>
      {shown.length === 0 && <Empty icon="history" title={say('No such change among the last ones')} />}
      {days(shown, now).map(([day, some]) => (
        <Panel key={day} title={day}>
          <ul className="web-list server-changes" aria-label={say('Changes of {day}', { day })}>
            {some.map((event) => (
              <li key={event.id}>
                <Icon name={KINDS[kindOf(event)].icon} />
                <div>
                  <b>{event.target_name || KINDS[kindOf(event)].label}</b>
                  <span className="sui-small sui-muted">{ACTIONS[event.action] ?? say('Put in order by the app')}</span>
                </div>
                <span className="sui-small sui-muted">{say('{time}, {who}', { time: clock(event.created_at), who: event.actor_name || event.actor_id })}</span>
              </li>
            ))}
          </ul>
        </Panel>
      ))}
      {events.length > 0 && <p className="sui-small sui-muted">{say('The last {count} changes are shown.', { count: events.length })}</p>}
    </>
  );
}
