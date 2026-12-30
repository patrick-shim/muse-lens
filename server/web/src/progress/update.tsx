// The version of the server, and the few moments of an update that need the owner.
import { useRef } from 'react';
import { Button, Notice, Panel, Status, ago, inEachLanguage, notesOf, shortDate } from 'muselens-ui';
import type { ServerUpdate, UpdateProblem } from '../../../generated/web-v1';
import { useAnswer } from '../base/live';
import { say } from '../words/say';

type Words = { title: string; text: string };

/** Problems that the owner should see at once. The server goes on working with all but the last. */
const PROBLEMS: Readonly<Record<Exclude<UpdateProblem, 'unreachable'>, Words>> = inEachLanguage(() => ({
  access_refused: {
    title: say('New versions cannot be looked for'),
    text: say('The access key for GitHub is missing or has expired. The server continues with the current version.'),
  },
  not_genuine: {
    title: say('The new version could not be trusted and was not installed'),
    text: say('Its signature or its files do not match. It has to be published again. The server continues with the current version.'),
  },
  not_fitting: {
    title: say('The new version cannot be installed on this server'),
    text: say('Nothing was changed. The server continues with the current version.'),
  },
  backup_failed: {
    title: say('The new version was not installed because the backup failed'),
    text: say('Check the free space of the backup folder. The server continues with the current version.'),
  },
  went_back: {
    title: say('The new version had a problem, so the server went back to the one before'),
    text: say('The server continues with the previous version. A corrected version is installed by itself.'),
  },
  needs_help: {
    title: say('The update of the server did not finish'),
    text: say('The version before is being started again. If this stays, look at the computer of the server.'),
  },
}));
/** Asking again helps only where the release itself was refused. */
const AGAIN: readonly UpdateProblem[] = ['went_back', 'backup_failed', 'not_fitting'];

/** What the update does at the moment, in one line. */
function doing(update: ServerUpdate): string {
  const version = update.next?.version ?? '';
  if (!update.automatic) return say('Automatic updates are not turned on.');
  switch (update.state) {
    case 'fetching':
      return say('The new version {version} is being downloaded.', { version });
    case 'waiting_for_owner':
      return say('The new version {version} waits for your yes.', { version });
    case 'waiting_for_work':
      return say('The new version {version} is installed when the current collections are done.', { version });
    case 'installing':
      return say('The new version {version} is being installed. The connection breaks for a moment.', { version });
    default:
      if (update.problem === 'unreachable') return say('GitHub cannot be reached. It is tried again by itself.');
      return update.problem ? say('This version stays in use.') : say('This is the newest version.');
  }
}

export function UpdateNotice({ update, read }: { update: ServerUpdate | undefined; read: () => void }) {
  // The first version that this page saw is the version it belongs to.
  const own = useRef<number | undefined>(undefined);
  own.current ??= update?.build;
  return (
    <>
      {update && own.current !== update.build && (
        <Notice
          tone="ok"
          title={say('The server now runs version {version}', { version: update.version })}
          actions={<Button onClick={() => location.reload()}>{say('Reload')}</Button>}
        >
          {say('Reload the page to use its new screens.')}
        </Notice>
      )}
      {update && <Asking update={update} read={read} />}
    </>
  );
}

function Asking({ update, read }: { update: ServerUpdate; read: () => void }) {
  const answer = useAnswer(update, read);
  const next = update.next;
  const failed = answer.failed && <span role="alert"> {answer.failed}</span>;
  if (update.state === 'waiting_for_owner' && next)
    return (
      <Notice
        tone="warn"
        title={say('Install the new version {version}?', { version: next.version })}
        actions={
          <Button tone="primary" disabled={answer.busy || answer.agreed} onClick={() => void answer.send()}>
            {answer.agreed ? say('Installed soon') : say('Install')}
          </Button>
        }
      >
        {say('This version changes the structure of the database. When the current collections are done, a backup is made first and then it is installed. If something goes wrong, the server goes back to the current version.')}{failed}
      </Notice>
    );
  const problem = update.problem;
  if (!problem || problem === 'unreachable') return null;
  return (
    <Notice
      tone={problem === 'needs_help' ? 'bad' : 'warn'}
      title={PROBLEMS[problem].title}
      {...(next && AGAIN.includes(problem)
        ? {
            actions: (
              <Button disabled={answer.busy || answer.agreed} onClick={() => void answer.send()}>
                {answer.agreed ? say('Tried again soon') : say('Install {version} again', { version: next.version })}
              </Button>
            ),
          }
        : {})}
    >
      {PROBLEMS[problem].text}
      {failed}
    </Notice>
  );
}

export function VersionPanel({ update, now }: { update: ServerUpdate; now: Date }) {
  const moving = ['fetching', 'waiting_for_work', 'installing'].includes(update.state ?? '');
  const notes = update.state === 'up_to_date' && !update.problem ? [] : update.next ? notesOf(update.next) : [];
  return (
    <Panel
      title={say('Server {version}', { version: update.version })}
      action={
        <Status tone={!update.automatic ? 'off' : update.problem || update.next ? 'warn' : 'ok'}>
          {moving ? say('Updating') : !update.automatic ? say('By hand') : update.next ? say('New version') : say('Newest')}
        </Status>
      }
    >
      <p>{doing(update)}</p>
      {notes.length > 0 && (
        <ul aria-label={say('What is new')}>
          {notes.map((note, index) => (
            <li key={index}>{note}</li>
          ))}
        </ul>
      )}
      <p className="sui-small sui-muted">
        {[
          say('Database {number}, build {build}', { number: update.database, build: update.build }),
          update.made && say('Made {when}', { when: shortDate(new Date(update.made), now) }),
          update.checked_at && say('Checked {when}', { when: ago(new Date(update.checked_at), now) }),
        ]
          .filter(Boolean)
          .join(' · ')}
      </p>
    </Panel>
  );
}
