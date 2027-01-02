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
const SAME: Readonly<Record<string, Kind>> = { campaign: 'job', post: 'job', asset: 'job', password: 'session', server_archive: 'configuration' };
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
  'job.claim': say('A computer took the collection'),
  'job.complete': say('The computer finished its part'),
  'job.fail': say('The computer could not finish it'),
  'job.release': say('The computer gave it back'),
  'job.discovery_restart': say('The list of posts is read from the beginning again'),
  'job.processing_upgrade': say('It continues with the newer rules for photos'),
  'job.select_queued_profile': say('Taken from another line into this one'),
  'job.skip_unavailable_profile': say('Left out, because the profile is off or was removed'),
  'job.leave_chosen_profile': say('Left to the computer that collects it regularly'),
  'job.take_late_profile': say('Taken over, because its computer is late'),
  'post.acquisition_skip': say('A post was left out after several tries'),
  'post.ownership_skip': say('A post of somebody else was left out'),
  'asset.lost_photo_taken_again': say('A photo that was missing is taken again'),
  'asset.given_up_photo_taken_again': say('A photo that could not be stored is taken again'),
  'asset.unsent_bytes_replaced': say('A photo came anew before it was sent'),
  'asset.unsubmitted_upload_adopted': say('A photo of an interrupted attempt was used'),
  'asset.unsubmitted_upload_initialized': say('A photo of an interrupted attempt is sent now'),
  'asset.unsubmitted_upload_recovered': say('A photo of an interrupted attempt was put right'),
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
  'archive_check.answer': say('The question about the NAS check was answered'),
  'archive_check.run': say('A check of the NAS was asked for'),
  'archive_check.schedule': say('The times of the NAS check changed'),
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
                  <span className="sui-small sui-muted">{ACTIONS[event.action] ?? say('Another change')}</span>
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
