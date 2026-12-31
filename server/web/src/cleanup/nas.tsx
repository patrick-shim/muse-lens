// The check of the whole NAS: what goes on, what the last one found, when it runs by itself, and
// the question about files that are gone. It changes records only, never a file.
import { useEffect, useState, type ReactNode } from 'react';
import {
  Button,
  Dialog,
  Icon,
  Notice,
  Panel,
  ProgressBar,
  Segmented,
  SettingRow,
  Skeleton,
  Stat,
  Status,
  Switch,
  Tag,
  TextField,
  ago,
  count,
  inEachLanguage,
  requestProblem,
  until,
  zoneName,
} from 'muselens-ui';
import type {
  ArchiveCheck,
  CheckKind,
  CheckQuestion,
  CheckReport,
  EndedCheck,
  FileChangeKind,
  FileProblemKind,
  RunningCheck,
} from '../../../generated/web-v1';
import { NotRead, Refused } from '../base/reading';
import { GoButton } from '../base/link';
import { leadsTo } from '../frame/screens';
import { useArchiveCheck, type Plan, type Send } from './check';
import { say } from '../words/say';

const STEPS: Readonly<Record<RunningCheck['step'], string>> = inEachLanguage(() => ({
  waiting: say('It starts soon'),
  listing: say('Reading the list of files'),
  reading: say('Reading new and changed photos'),
  writing: say('Bringing the records in line'),
  rereading: say('Reading every photo again'),
}));
const KINDS: Readonly<Record<CheckKind, string>> = inEachLanguage(() => ({ quick: say('Quick check'), full: say('Check of every photo'), preview: say('Preview') }));
const CHANGES: Readonly<Record<FileChangeKind, string>> = inEachLanguage(() => ({
  added: say('Added'),
  moved: say('Moved'),
  edited: say('Changed'),
  missing: say('Gone'),
  unseen: say('Not seen'),
}));
const PROBLEMS: Readonly<Record<FileProblemKind, { title: string; todo: string }>> = inEachLanguage(() => ({
  damaged: { title: say('Its content is not what was saved'), todo: say('Put the file of a backup in its place. Without one, delete it, and the next collection gets it again.') },
  unusable: { title: say('It does not open as a photo'), todo: say('Look at it, and delete it on the NAS if you do not need it.') },
  name_collision: { title: say('Another file has almost the same name'), todo: say('Mac and Windows cannot tell the two apart. Rename one of them.') },
  name_in_use: { title: say('A photo that is gone had this name'), todo: say('Answer about the photos that are gone, and the next check solves it.') },
  folder_not_readable: { title: say('The folder could not be read'), todo: say('Check the permissions of this folder on the NAS.') },
}));

function Question({ question, busy, send }: { question: CheckQuestion; busy: boolean; send: Send }) {
  // The list that is read is the list that is answered, also when the check finds more meanwhile.
  const [read, setRead] = useState<CheckQuestion>();
  const answer = (yes: boolean) => {
    if (read) void send('answer', { until: read.until, yes });
    setRead(undefined);
  };
  const files = { count: question.files };
  return (
    <>
      <Notice
        tone="warn"
        title={question.declined ? say('{count} photo is still not in its place|{count} photos are still not in their place', files) : say('{count} photo is gone. Did you delete it yourself?|{count} photos are gone. Did you delete them yourself?', files)}
        actions={
          <Button tone={question.declined ? 'plain' : 'primary'} onClick={() => setRead(question)}>
            {question.declined ? say('Answer again') : say('See the list and answer')}
          </Button>
        }
      >
        {question.declined
          ? say('You said that you did not delete them, so the records stay. It solves itself when the photos are back.')
          : say('So many went at once that you are asked first. The records stay as they are until you answer.')}
      </Notice>
      <Dialog
        open={Boolean(read)}
        title={say('Did you delete {count} photo yourself?|Did you delete {count} photos yourself?', { count: read?.files ?? 0 })}
        onClose={() => setRead(undefined)}
        footer={
          <>
            <Button disabled={busy} onClick={() => answer(false)}>
              {say('No, leave the records')}
            </Button>
            <Button tone="primary" disabled={busy} onClick={() => answer(true)}>
              {say('Yes, I deleted them')}
            </Button>
          </>
        }
      >
        {read && read.folders.length > 0 && <p>{say('Whole folders are empty: {folders}', { folders: read.folders.join(', ') })}</p>}
        {read && <Paths label={say('Photos that are gone')} paths={read.paths} all={read.files} />}
        <p className="sui-muted">
          {say('With yes they leave the gallery too. They come back when the files are on the NAS again.')}
        </p>
      </Dialog>
    </>
  );
}

function Paths({ label, paths, all }: { label: string; paths: readonly string[]; all: number }) {
  return (
    <>
      <ul className="cln-paths" aria-label={label}>
        {paths.map((path) => (
          <li key={path}>{path}</li>
        ))}
      </ul>
      {all > paths.length && <p className="sui-small sui-muted">{say('And {count} more photo.|And {count} more photos.', { count: all - paths.length })}</p>}
    </>
  );
}

function Running({ running }: { running: RunningCheck }) {
  const known = running.of > 0;
  return (
    <div className="cln-check">
      <p>
        <b>{STEPS[running.step]}</b>
        {known && ` ${say('{done} of {all} photos', { done: count(running.done), all: count(running.of) })}`}
      </p>
      <ProgressBar
        label={say('How much is checked')}
        value={known ? running.done : undefined}
        max={running.of}
        still={running.step === 'waiting'}
      />
      <p className="sui-small sui-muted">{say('It continues when you close this page, and so does collecting.')}</p>
    </div>
  );
}

const Row = ({ mark, path, children }: { mark: ReactNode; path: string; children?: ReactNode }) => (
  <li>
    {mark}
    <span>
      <span className="cln-name">{path}</span>
      {children}
    </span>
  </li>
);

function Report({ report, preview }: { report: CheckReport; preview: boolean }) {
  const numbers = [
    [report.files, say('Photos on the NAS')],
    [report.added, preview ? say('To add') : say('Added')],
    [report.moved, say('Moved')],
    [report.edited, say('Changed')],
    [report.missing, say('Gone')],
  ] as const;
  const still = report.added + report.moved + report.edited + report.missing + report.unseen === 0;
  return (
    <>
      <div className="cln-numbers">
        {numbers.map(([value, label]) => (
          <Stat key={label} value={count(value)} label={label} />
        ))}
      </div>
      {still && report.problem_count === 0 && <p>{say('Nothing has changed. The NAS and the records are the same.')}</p>}
      {report.unseen > 0 && (
        <p>{say('{count} photo is not seen for the first time. If the next check does not find it either, it counts as gone.|{count} photos are not seen for the first time. If the next check does not find them either, they count as gone.', { count: report.unseen })}</p>
      )}
      {report.later > 0 && <p>{say('{count} photo is still being written or has not had its turn and is checked next time.|{count} photos are still being written or have not had their turn and are checked next time.', { count: report.later })}</p>}
      {report.renamed_folders.length > 0 && (
        <Notice
          icon="folder"
          title={say('A folder was renamed')}
          actions={<GoButton href={leadsTo('profiles')}>{say('Change the folder of the profile')}</GoButton>}
        >
          {report.renamed_folders.map(({ from, to }) => `${from} → ${to}`).join(', ')}. {say('Change the folder of the profile too, or new photos go to a folder with the old name.')}
        </Notice>
      )}
      {report.problems.length > 0 && (
        <section>
          <h3>{say('To look at: {count}', { count: count(report.problem_count) })}</h3>
          <ul className="cln-found" aria-label={say('To look at')}>
            {report.problems.map((one) => (
              <Row key={`${one.kind} ${one.path}`} mark={<Icon name="triangle-alert" />} path={one.path}>
                <span className="sui-small sui-muted">
                  {PROBLEMS[one.kind].title}. {PROBLEMS[one.kind].todo}
                </span>
              </Row>
            ))}
          </ul>
        </section>
      )}
      {report.changes.length > 0 && (
        <details className="cln-changes">
          <summary>{say('Show the changed photos')}</summary>
          <ul className="cln-found" aria-label={say('Changed photos')}>
            {report.changes.map((one) => (
              <Row key={`${one.kind} ${one.path}`} mark={<Tag>{CHANGES[one.kind]}</Tag>} path={one.path}>
                {one.from && <span className="sui-small sui-muted">{say('Before: {path}', { path: one.from })}</span>}
              </Row>
            ))}
          </ul>
        </details>
      )}
    </>
  );
}

function Ended({ run }: { run: EndedCheck }) {
  const preview = run.kind === 'preview';
  const title = preview ? say('What a check would do') : say('Last result');
  return (
    <Panel
      title={title}
      action={<Status tone={run.failed ? 'warn' : 'ok'}>{`${KINDS[run.kind]}, ${ago(new Date(run.ended_at))}`}</Status>}
      className="cln-result"
    >
      {preview && <p>{say('This is a preview. Nothing was changed yet.')}</p>}
      {run.failed ? (
        <p>
          <b>{requestProblem(run.failed).title}</b> {say('It could not be checked, so the records stay as they are. See whether the NAS is on and check again.')}
        </p>
      ) : (
        run.report && <Report report={run.report} preview={preview} />
      )}
    </Panel>
  );
}

const HOURS = [1, 3, 6, 12, 24];
const clock = (minutes: number) =>
  `${String(Math.floor(minutes / 60)).padStart(2, '0')}:${String(minutes % 60).padStart(2, '0')}`;

/** When it is done by itself. It is a setting, and seen beside the check. */
export function Schedule({ check, plan }: { check: ArchiveCheck; plan: Plan }) {
  const { schedule } = check;
  const [time, setTime] = useState(clock(schedule.full_at));
  useEffect(() => setTime(clock(schedule.full_at)), [schedule.full_at]);
  const hours = HOURS.includes(schedule.every_hours) ? HOURS : [...HOURS, schedule.every_hours].sort((a, b) => a - b);
  const keep = () => {
    const [hour = NaN, minute = NaN] = time.split(':').map(Number);
    const at = hour * 60 + minute;
    if (Number.isNaN(at)) setTime(clock(schedule.full_at));
    else if (at !== schedule.full_at) void plan({ full_at: at }).then((kept) => kept || setTime(clock(schedule.full_at)));
  };
  return (
    <Panel title={say('Check by itself')} className="cln-result">
      <SettingRow title={say('Check at set times')} note={schedule.on ? say('It is on') : say('It is off, and a check runs only when you start it')}>
        <Switch label={say('Check at set times')} checked={schedule.on} onChange={(on) => void plan({ on })} />
      </SettingRow>
      {schedule.on && (
        <>
          <SettingRow
            title={say('Look for changes')}
            note={check.next_quick ? say('Next {when}', { when: until(new Date(check.next_quick)) }) : say('Compares the lists only and is done quickly')}
          >
            <Segmented
              label={say('How often to look for changes')}
              options={hours.map((hour) => ({ value: String(hour), label: hour === 24 ? say('1 day') : say('{hours} hr', { hours: hour }) }))}
              value={String(schedule.every_hours)}
              onChange={(value) => void plan({ every_hours: Number(value) })}
            />
          </SettingRow>
          <SettingRow
            title={say('Read every photo again')}
            note={[say('Every day from this time on it reads a part and finds damaged photos.'), zoneName(check.zone), check.next_full && say('Next {when}', { when: until(new Date(check.next_full)) })].filter(Boolean).join(' ')}
          >
            <TextField
              label={say('Time at which reading every photo starts')}
              hideLabel
              type="time"
              value={time}
              onChange={(event) => setTime(event.target.value)}
              onBlur={keep}
            />
          </SettingRow>
        </>
      )}
      {check.full.of > 0 && (
        <p className="sui-small sui-muted">
          {say('{done} of {all} photos were read again. It continues from there next time.', { done: count(check.full.done), all: count(check.full.of) })}
        </p>
      )}
      {check.full.finished_at && (
        <p className="sui-small sui-muted">{say('Every photo was last read {when}', { when: ago(new Date(check.full.finished_at)) })}</p>
      )}
    </Panel>
  );
}

export function NasCheck() {
  const { check, problem, refused, busy, read, send, plan } = useArchiveCheck();
  const failed = <NotRead problem={problem} again={read} />;
  if (!check) return problem ? failed : <Skeleton height={320} />;
  const run = (kind: CheckKind) => void send('run', { kind });
  const { running } = check;
  return (
    <div className="cln-nas">
      <div>
        {failed}
        <Refused problem={refused} />
        {check.question && <Question question={check.question} busy={busy} send={send} />}
        <Panel
          title={running ? KINDS[running.kind] : say('Check now')}
          action={running ? <Status>{say('Running')}</Status> : undefined}
        >
          {running ? (
            <Running running={running} />
          ) : (
            <div className="cln-check">
              <p>
                {check.last
                  ? say('Press it after you have tidied photos on the NAS yourself.')
                  : say('It was never checked. A preview shows first what would change.')}
              </p>
              <div className="cln-actions">
                <Button tone="primary" icon="refresh-cw" disabled={busy} onClick={() => run('quick')}>
                  {say('Check now')}
                </Button>
                <Button disabled={busy} onClick={() => run('preview')}>
                  {say('Preview')}
                </Button>
                <Button tone="quiet" disabled={busy} onClick={() => run('full')}>
                  {say('Read every photo again')}
                </Button>
              </div>
              <p className="sui-small sui-muted">
                {say('Reading every photo again finds damaged ones too. With many photos it takes hours and is done in parts.')}
              </p>
            </div>
          )}
        </Panel>
        {check.preview && <Ended run={check.preview} />}
        {check.last && <Ended run={check.last} />}
      </div>
      <Schedule check={check} plan={plan} />
    </div>
  );
}
