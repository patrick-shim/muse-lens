// Finding, adding, removing and ordering profiles. The server pages and the app show this
// same screen, each with its own way to reach the server.
import { useEffect, useRef, useState, type FormEvent } from 'react';
import type {
  Profile,
  ProfilePriority,
  RunningJob,
} from '../../scrapper-server/generated/web-v1';
import { Button, Segmented, TextField } from './controls';
import { Empty, Notice, ProgressBar, Skeleton, Tag } from './display';
import { ago, count, profileLabel } from './format';
import { Icon } from './icons';
import { Dialog, Page, PageHead } from './layout';
import type { ProfileFilter, useProfiles } from './profile-list';
import { ProfileList, ProfileRow } from './profiles';
import { Problem, isProblem, type ProfileRequests } from './requests';
import { requestProblem, waiting } from './words';

export type ManageProfilesProps = ReturnType<typeof useProfiles> & {
  requests: ProfileRequests;
  /** Photos for the rows by the name of the account. Never on a page that opens outside. */
  pictures?: Readonly<Record<string, string>>;
  /** What the computers do now, where the program knows it. */
  running?: readonly RunningJob[] | undefined;
  now: Date;
  search: string;
  onSearch: (search: string) => void;
  filter: ProfileFilter;
  onFilter: (filter: ProfileFilter) => void;
};

const PRIORITIES: readonly { value: ProfilePriority; label: string }[] = [
  { value: 'normal', label: '보통' },
  { value: 'high', label: '높음' },
  { value: 'highest', label: '가장 높음' },
];
const priorityName = (priority: ProfilePriority) =>
  PRIORITIES.find((p) => p.value === priority)!.label;

const asProblem = (error: unknown) => {
  if (isProblem(error)) return error;
  throw error;
};
const said = (name: string, problem: Problem) => {
  const words = requestProblem(problem.code);
  return [`${name}: ${words.title}.`, words.doing, words.youCan].filter(Boolean).join(' ');
};

/** The account in what was typed or pasted: a name, `@name` or the address of its page. */
export function accountName(text: string): string {
  const address = /instagram\.com\/([^/?#\s]+)/i.exec(text);
  return (address?.[1] ?? text).trim().replace(/^@/, '').toLowerCase();
}
const pasted = (text: string) => (/instagram\.com\/[^/?#\s]/i.test(text) ? accountName(text) : text);

const postsDone = (job: RunningJob) =>
  job.post != null && job.posts != null ? { value: job.post, max: job.posts } : {};

function RowState({ profile, job, now }: { profile: Profile; job?: RunningJob; now: Date }) {
  if (profile.state === 'archived') return null;
  if (job)
    return (
      <>
        <b>{job.computer}에서 수집 중</b>
        <div className="sui-small sui-muted">저장 {count(job.photos_saved)}장</div>
        <ProgressBar label={`${profile.username} 진행`} {...postsDone(job)} />
      </>
    );
  const work = profile.work;
  if (work?.waiting && work.waiting !== 'profile_off') {
    const words = waiting(work.waiting, work.until ? new Date(work.until) : undefined, now);
    return <Tag {...(words.tone === 'ok' ? {} : { tone: words.tone })}>{words.label}</Tag>;
  }
  if (profile.state === 'paused') return null;
  if (work && !work.waiting)
    return <Tag tone="select">{work.computer ? `${work.computer}에서 수집 중` : '수집 중'}</Tag>;
  return null;
}
const labelOf = (profile: Profile) => profileLabel(profile.username, profile.folder);
const about = (profile: Profile, now: Date) =>
  `${profile.state === 'paused' ? '꺼짐 · ' : ''}${count(profile.photos)}장 · ${profile.last_check ? `${ago(new Date(profile.last_check), now)} 확인` : '아직 수집 전'}`;

/** The priority of a profile, changed without opening it. */
function PriorityPick({
  profile,
  disabled,
  onChange,
}: {
  profile: Profile;
  disabled: boolean;
  onChange: (priority: ProfilePriority) => void;
}) {
  return (
    <span className="manage-priority" data-priority={profile.priority}>
      <select
        aria-label={`${profile.username} 우선순위`}
        value={profile.priority}
        disabled={disabled}
        onChange={(event) => onChange(event.target.value as ProfilePriority)}
      >
        {PRIORITIES.map((p) => (
          <option key={p.value} value={p.value}>
            {p.label}
          </option>
        ))}
      </select>
      <Icon name="chevron-down" />
    </span>
  );
}

type Message = { tone: 'ok' | 'bad'; text: string; undo?: () => void };
/** An open profile, or a new one with the name to start from. */
type Editing = Profile | { newName: string };
const isNew = (editing: Editing): editing is { newName: string } => 'newName' in editing;

export function ManageProfiles(props: ManageProfilesProps) {
  const { list, requests, now, search, filter } = props;
  const [text, setText] = useState(search);
  const [editing, setEditing] = useState<Editing>();
  const [message, setMessage] = useState<Message>();
  const [busy, setBusy] = useState<ReadonlySet<number>>(new Set());
  const finder = useRef<HTMLDivElement>(null);

  const { onSearch } = props;
  useEffect(() => {
    const timer = setTimeout(() => onSearch(text.trim()), 150);
    return () => clearTimeout(timer);
  }, [text, onSearch]);
  useEffect(() => {
    if (!message) return;
    const timer = setTimeout(() => setMessage(undefined), message.undo ? 12_000 : 8_000);
    return () => clearTimeout(timer);
  }, [message]);
  useEffect(() => {
    const find = (event: KeyboardEvent) => {
      if (event.key.toLowerCase() !== 'f' || !(event.ctrlKey || event.metaKey)) return;
      const input = finder.current?.querySelector('input');
      if (!input || document.querySelector('dialog[open]')) return;
      event.preventDefault();
      input.focus();
      input.select();
    };
    addEventListener('keydown', find);
    return () => removeEventListener('keydown', find);
  }, []);

  // The next page arrives when the end of the list comes near.
  const end = useRef<HTMLDivElement>(null);
  const more = useRef(props.more);
  more.current = props.more;
  const shown = list?.profiles.length ?? 0;
  const next = props.old ? undefined : list?.next;
  useEffect(() => {
    const element = end.current;
    if (!element || !next) return;
    const watch = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        watch.disconnect();
        more.current();
      },
      { rootMargin: '600px' },
    );
    watch.observe(element);
    return () => watch.disconnect();
  }, [shown, next]);

  const running = new Map(props.running?.map((job) => [job.profile_id, job]));

  /** A change made in the list itself. */
  const act = async (
    profile: Profile,
    step: 'pause' | 'resume' | 'priority' | 'restore',
    content: { priority?: ProfilePriority },
    done: (answer: Profile) => string,
  ) => {
    if (busy.has(profile.id)) return;
    setBusy((old) => new Set(old).add(profile.id));
    try {
      const answer = await requests.change('POST', `/${profile.id}/${step}`, {
        version: profile.version,
        ...content,
      });
      props.replace(answer);
      setMessage({ tone: 'ok', text: done(answer) });
    } catch (error) {
      const problem = asProblem(error);
      if (problem.profile) props.replace(problem.profile);
      setMessage({ tone: 'bad', text: said(labelOf(profile), problem) });
    } finally {
      setBusy((old) => new Set([...old].filter((id) => id !== profile.id)));
      props.read(true);
    }
  };
  const turn = (profile: Profile, on: boolean) =>
    void act(
      profile,
      on ? 'resume' : 'pause',
      {},
      (p) => `${labelOf(p)} 수집을 ${on ? '켰습니다' : '껐습니다'}.`,
    );
  const prioritize = (profile: Profile, priority: ProfilePriority) =>
    void act(
      profile,
      'priority',
      { priority },
      (p) => `${labelOf(p)} 우선순위: ${priorityName(p.priority)}. 다음 전체 수집부터 적용됩니다.`,
    );
  const restore = (profile: Profile) =>
    void act(profile, 'restore', {}, (p) => `${labelOf(p)} 프로필을 다시 넣고 수집을 켰습니다.`);

  const typed = accountName(search);
  const addable = filter !== 'archived' && /^[a-z0-9._]{1,30}$/.test(typed);

  return (
    <Page>
      <PageHead
        title={list ? `프로필 ${count(list.total)}개` : '프로필'}
        lead={
          filter === 'archived'
            ? '수집에서 뺀 프로필입니다. 사진과 기록은 그대로 있고, 언제든 다시 넣을 수 있습니다.'
            : '모두 수집할 때 우선순위가 높은 프로필부터 받습니다.'
        }
      >
        <div ref={finder}>
          <TextField
            raised
            hideLabel
            label="프로필 찾기"
            icon="search"
            type="search"
            placeholder="이름, 폴더로 찾기"
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            value={text}
            onChange={(event) => setText(pasted(event.target.value))}
          />
        </div>
        <Button tone="primary" icon="plus" onClick={() => setEditing({ newName: '' })}>
          프로필 추가
        </Button>
      </PageHead>
      <div className="manage-bar">
        <Segmented<ProfileFilter>
          label="보기"
          value={filter}
          onChange={props.onFilter}
          options={[
            { value: '', label: '전체' },
            { value: 'on', label: '켜짐' },
            { value: 'paused', label: '꺼짐' },
            { value: 'archived', label: '보관함' },
          ]}
        />
        <div className="manage-toast" role="status">
          {message && (
            <div data-tone={message.tone}>
              {message.text}
              {message.undo && (
                <button
                  type="button"
                  onClick={() => {
                    setMessage(undefined);
                    message.undo?.();
                  }}
                >
                  되돌리기
                </button>
              )}
            </div>
          )}
        </div>
      </div>
      {!list ? (
        props.problem ? null : (
          <Skeleton />
        )
      ) : list.profiles.length === 0 ? (
        <Empty
          icon={search ? 'search' : 'users'}
          title={
            search
              ? '찾는 프로필이 없습니다'
              : filter === 'archived'
                ? '보관함이 비어 있습니다'
                : '프로필이 없습니다'
          }
        >
          <p>
            {search
              ? '이름이나 폴더의 일부만 입력해도 됩니다.'
              : filter === 'archived'
                ? '프로필을 빼면 여기에 남습니다.'
                : '프로필 추가를 눌러 시작하세요.'}
          </p>
          {search && addable && (
            <Button icon="plus" onClick={() => setEditing({ newName: typed })}>
              {typed} 추가하기
            </Button>
          )}
        </Empty>
      ) : (
        <div className="manage-list" aria-busy={props.old}>
          <ProfileList label="프로필">
            {list.profiles.map((profile) => {
              const job = running.get(profile.id);
              const archived = profile.state === 'archived';
              const picture = props.pictures?.[profile.username];
              return (
                <ProfileRow
                  key={profile.id}
                  name={labelOf(profile)}
                  {...(picture ? { avatar: picture } : {})}
                  detail={about(profile, now)}
                  enabled={profile.state === 'on'}
                  {...(archived ? {} : { onEnabled: (on: boolean) => turn(profile, on) })}
                  onOpen={() => setEditing(profile)}
                  state={<RowState profile={profile} now={now} {...(job ? { job } : {})} />}
                  end={
                    archived ? (
                      <Button
                        icon="rotate-ccw"
                        aria-label={`${profile.username} 다시 넣기`}
                        disabled={busy.has(profile.id)}
                        onClick={() => restore(profile)}
                      >
                        다시 넣기
                      </Button>
                    ) : (
                      <PriorityPick
                        profile={profile}
                        disabled={busy.has(profile.id)}
                        onChange={(priority) => prioritize(profile, priority)}
                      />
                    )
                  }
                />
              );
            })}
          </ProfileList>
        </div>
      )}
      {next && (
        <div ref={end} className="manage-more">
          <Button onClick={props.more} disabled={props.loading}>
            더 보기 ({count(shown)} / {count(list?.total ?? 0)})
          </Button>
        </div>
      )}
      <Editor
        requests={requests}
        editing={editing}
        onClose={() => setEditing(undefined)}
        onSaved={(profile, text, close, undo) => {
          props.replace(profile);
          props.read(true);
          if (close) setEditing(undefined);
          setMessage({ tone: 'ok', text, ...(undo ? { undo: () => restore(profile) } : {}) });
        }}
        onLost={(name, problem) => {
          setMessage({ tone: 'bad', text: said(name, problem) });
          props.read(true);
        }}
        onChanged={props.replace}
        onRestore={(profile) => {
          setEditing(undefined);
          restore(profile);
        }}
      />
    </Page>
  );
}

function Editor({
  requests,
  editing,
  onClose,
  onSaved,
  onLost,
  onChanged,
  onRestore,
}: {
  requests: ProfileRequests;
  editing: Editing | undefined;
  onClose: () => void;
  /** `close` is false when the form of this answer is no longer the open one. */
  onSaved: (profile: Profile, message: string, close: boolean, undo: boolean) => void;
  /** A refusal that arrived after its form was closed. */
  onLost: (name: string, problem: Problem) => void;
  onChanged: (profile: Profile) => void;
  onRestore: (profile: Profile) => void;
}) {
  /** The profile the form was filled from, or nothing for a new one. */
  const [base, setBase] = useState<Profile>();
  const [username, setUsername] = useState('');
  const [folder, setFolder] = useState<string>();
  const [priority, setPriority] = useState<ProfilePriority>('normal');
  const [problem, setProblem] = useState<Problem>();
  const [saving, setSaving] = useState(false);
  const [removing, setRemoving] = useState(false);
  const opened = useRef<Editing>(undefined);
  /** Counts the openings, so an answer knows whether its form is still the open one. */
  const opening = useRef(0);
  if (opened.current !== editing) {
    opened.current = editing;
    opening.current += 1;
    if (editing !== undefined) {
      const profile = isNew(editing) ? undefined : editing;
      setBase(profile);
      setUsername(isNew(editing) ? editing.newName : editing.username);
      setFolder(profile ? (profile.folder ?? '') : undefined);
      setPriority(profile?.priority ?? 'normal');
      setProblem(undefined);
      setRemoving(false);
      setSaving(false);
    }
  }
  const creating = editing !== undefined && isNew(editing);
  const archived = base?.state === 'archived';
  // A new profile's folder follows its name until the owner types one.
  const folderValue = folder ?? accountName(username);

  const run = async (
    send: (seen: (profile: Profile) => void) => Promise<Profile>,
    done: (profile: Profile) => string,
    undo = false,
  ) => {
    const form = opening.current;
    const name = (creating ? username.trim() : base?.username) ?? '';
    const isOpen = () => opening.current === form && opened.current !== undefined;
    const seen = (profile: Profile) => {
      if (isOpen()) setBase(profile);
      onChanged(profile);
    };
    setSaving(true);
    setProblem(undefined);
    try {
      const answer = await send(seen);
      onSaved(answer, done(answer), opening.current === form, undo);
    } catch (error) {
      const refused = asProblem(error);
      if (!isOpen()) {
        // The form is gone, so say it where the list is.
        onLost(name, refused);
        return;
      }
      setProblem(refused);
      setRemoving(false);
      const now = refused.profile;
      if (now && base) {
        // Keep what the owner typed. A field the owner left alone takes the present value.
        if (username === base.username) setUsername(now.username);
        if (folderValue === (base.folder ?? '')) setFolder(now.folder ?? '');
        if (priority === base.priority) setPriority(now.priority);
        seen(now);
      }
    } finally {
      if (opening.current === form) setSaving(false);
    }
  };
  const save = (event: FormEvent) => {
    event.preventDefault();
    if (saving || archived) return;
    const content = { username: accountName(username), folder: folderValue.trim() };
    if (creating) {
      let ordered = true;
      void run(
        async () => {
          const made = await requests.change('POST', '', content);
          if (priority === 'normal') return made;
          // The profile exists now, so a failure here is told and does not undo it.
          return requests
            .change('POST', `/${made.id}/priority`, { version: made.version, priority })
            .catch(() => {
              ordered = false;
              return made;
            });
        },
        (profile) =>
          ordered
            ? `${labelOf(profile)} 프로필을 추가했습니다. 앱이 다음에 수집을 시작할 때부터 받습니다.`
            : `${labelOf(profile)} 프로필을 추가했지만 우선순위는 저장하지 못했습니다. 목록에서 다시 골라 주세요.`,
      );
      return;
    }
    const from = base!;
    void run(
      async (seen) => {
        let now = from;
        if (content.username !== now.username || content.folder !== (now.folder ?? '')) {
          now = await requests.change('PUT', `/${now.id}`, { ...content, version: now.version });
          seen(now);
        }
        return priority === now.priority
          ? now
          : requests.change('POST', `/${now.id}/priority`, { version: now.version, priority });
      },
      (profile) => `${labelOf(profile)} 프로필을 저장했습니다. 다음 수집부터 적용됩니다.`,
    );
  };
  const remove = () =>
    void run(
      () => requests.change('POST', `/${base!.id}/archive`, { version: base!.version }),
      (profile) => `${labelOf(profile)} 프로필을 뺐습니다. 사진과 기록은 그대로 있습니다.`,
      true,
    );

  const nameProblem =
    problem?.code === 'profile_exists'
      ? `${requestProblem(problem.code).title}. ${requestProblem(problem.code).youCan}`
      : undefined;
  const folderProblem =
    problem?.code === 'folder_taken' || problem?.code === 'folder_retained'
      ? `${requestProblem(problem.code).title}. ${requestProblem(problem.code).youCan}`
      : undefined;
  const words = problem && !nameProblem && !folderProblem ? requestProblem(problem.code) : undefined;
  const changedNames = problem?.profile
    ? `지금 서버의 값: ${problem.profile.username} · ${problem.profile.folder ?? ''}`
    : undefined;

  return (
    <Dialog
      sheet
      open={editing !== undefined}
      title={creating ? '프로필 추가' : (base ? labelOf(base) : '')}
      onClose={onClose}
      footer={
        archived ? (
          <Button tone="primary" icon="rotate-ccw" onClick={() => onRestore(base!)}>
            다시 넣기
          </Button>
        ) : (
          <>
            {!creating && (
              <Button tone="danger" disabled={saving} onClick={() => setRemoving(true)}>
                빼기
              </Button>
            )}
            <Button tone="primary" type="submit" form="manage-profile" disabled={saving}>
              {saving ? '저장 중' : creating ? '추가' : '저장'}
            </Button>
          </>
        )
      }
    >
      {words && (
        <Notice tone={words.tone} title={words.title}>
          {words.doing} {words.youCan} {changedNames}
        </Notice>
      )}
      {removing && (
        <Notice
          tone="warn"
          title="수집에서 뺄까요?"
          actions={
            <>
              <Button tone="primary" disabled={saving} onClick={remove}>
                수집에서 빼기
              </Button>
              <Button onClick={() => setRemoving(false)}>그만두기</Button>
            </>
          }
        >
          NAS의 사진과 수집 기록은 <b>지우지 않습니다</b>. 새 사진만 더 받지 않습니다. 보관함에서 언제든
          다시 넣을 수 있습니다.
        </Notice>
      )}
      {base && (
        <p className="sui-muted">
          사진 {count(base.photos)}장 ·{' '}
          {base.last_check ? `${ago(new Date(base.last_check))} 확인` : '아직 수집 전'}
          {archived && ' · 수집에서 뺀 프로필입니다'}
        </p>
      )}
      <form id="manage-profile" className="manage-form" onSubmit={save}>
        <TextField
          label="인스타그램 이름"
          value={username}
          required
          maxLength={200}
          autoCapitalize="none"
          autoCorrect="off"
          spellCheck={false}
          autoFocus={creating}
          disabled={archived}
          readOnly={saving}
          note={creating ? '이름이나 프로필 주소를 붙여 넣으세요' : '영문, 숫자, 점, 밑줄'}
          {...(nameProblem ? { problem: nameProblem } : {})}
          onChange={(event) => setUsername(pasted(event.target.value))}
        />
        <TextField
          label="NAS 폴더"
          icon="folder"
          value={folderValue}
          required
          disabled={archived}
          readOnly={saving}
          note={creating ? '따로 정하지 않으면 이름과 같습니다' : '다음 수집부터 적용됩니다'}
          {...(folderProblem ? { problem: folderProblem } : {})}
          onChange={(event) => setFolder(event.target.value)}
        />
        {!archived && (
          <div className="sui-field">
            <span className="manage-label">우선순위</span>
            <div>
              <Segmented
                label="우선순위"
                options={PRIORITIES}
                value={priority}
                onChange={setPriority}
              />
            </div>
            <p className="sui-field-note">
              모두 수집할 때 높은 것부터 받습니다. 진행 중인 수집의 순서는 바뀌지 않습니다.
            </p>
          </div>
        )}
      </form>
    </Dialog>
  );
}
