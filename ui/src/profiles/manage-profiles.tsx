// Finding, adding, removing and ordering profiles. The server pages and the app show this
// same screen, each with its own way to reach the server.
import { useEffect, useState, type ReactNode } from 'react';
import type { Profile, RunningJob } from '../../../server/generated/web-v1';
import { Button, Segmented, TextField } from '../parts/controls';
import { Empty, Skeleton } from '../parts/display';
import { count } from '../words/format';
import { Page, PageHead } from '../parts/layout';
import { useChanges } from './manage-profiles/changes';
import { Editor } from './manage-profiles/editor';
import { useEditing, useFindKey, useNearEnd } from './manage-profiles/hooks';
import { ManagedRow, type Choosing } from './manage-profiles/row';
import { accountName, pasted, said } from './manage-profiles/words';
import type { ProfileFilter, useProfiles } from './profile-list';
import { ProfileList } from './profiles';
import type { ProfileRequests } from './requests';
import { say } from '../words/say';

export { accountName };

export type ManageProfilesProps = ReturnType<typeof useProfiles> & {
  requests: ProfileRequests;
  /** Photos for the rows by the name of the account. Never on a page that opens outside. */
  pictures?: Readonly<Record<string, string>>;
  /** What the computers do now, where the program knows it. */
  running?: readonly RunningJob[] | undefined;
  /** One more thing that this program can do with a profile. */
  extra?: (profile: Profile) => ReactNode;
  /** Which computer has this profile for itself, also while several are being chosen. */
  held?: (profile: Profile) => ReactNode;
  /** Several are being chosen, and what can be done with them stands above the list. */
  choosing?: Choosing | undefined;
  tools?: ReactNode;
  /** Opens with the form for a new profile. */
  adding?: boolean;
  /** Where the program itself knows which profile is open, as by an address. It is told of each change. */
  opened?: Profile | undefined;
  onOpened?: (profile: Profile | undefined) => void;
  /** What the program leads to from an open profile. */
  beside?: (profile: Profile) => ReactNode;
  now: Date;
  search: string;
  onSearch: (search: string) => void;
  filter: ProfileFilter;
  onFilter: (filter: ProfileFilter) => void;
};

/** Why the list is empty, and a way to add the name that was looked for. */
function NothingShown({
  search,
  archived,
  typed,
  onAdd,
}: {
  search: string;
  archived: boolean;
  typed?: string;
  onAdd?: () => void;
}) {
  const [title, words] = search
    ? [say('No such profile'), say('A part of the name or folder is enough.')]
    : archived
      ? [say('No removed profiles'), say('Profiles that you remove are kept here.')]
      : [say('No profiles'), say('Press Add a profile to begin.')];
  return (
    <Empty icon={search ? 'search' : 'users'} title={title!}>
      <p>{words}</p>
      {search && onAdd && (
        <Button icon="plus" onClick={onAdd}>
          {say('Add {name}', { name: typed ?? '' })}
        </Button>
      )}
    </Empty>
  );
}

export function ManageProfiles(props: ManageProfilesProps) {
  const { list, requests, now, search, filter } = props;
  const [text, setText] = useState(search);
  const [editing, setEditing] = useEditing(props);
  const changes = useChanges(requests, props);
  const { message, setMessage, restore } = changes;
  const finder = useFindKey();

  const { onSearch } = props;
  useEffect(() => {
    const timer = setTimeout(() => onSearch(text.trim()), 150);
    return () => clearTimeout(timer);
  }, [text, onSearch]);
  const shown = list?.profiles.length ?? 0;
  const next = props.old ? undefined : list?.next;
  const end = useNearEnd(shown, next, props.more);
  const running = new Map(props.running?.map((job) => [job.profile_id, job]));

  const typed = accountName(search);
  const addable = filter !== 'archived' && /^[a-z0-9._]{1,30}$/.test(typed);

  return (
    <Page>
      <PageHead
        title={list ? say('{count} profile|{count} profiles', { count: count(list.total) }) : say('Profiles')}
        lead={
          filter === 'archived'
            ? say('These profiles were removed from collecting. Their photos and records are kept, and you can put them back at any time.')
            : say('When all are collected, profiles with a higher priority come first.')
        }
      >
        <div ref={finder}>
          <TextField
            raised
            hideLabel
            label={say('Find a profile')}
            icon="search"
            type="search"
            placeholder={say('Find by name or folder')}
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            value={text}
            onChange={(event) => setText(pasted(event.target.value))}
          />
        </div>
        <Button tone="primary" icon="plus" onClick={() => setEditing({ newName: '' })}>
          {say('Add a profile')}
        </Button>
      </PageHead>
      <div className="manage-bar">
        <Segmented<ProfileFilter>
          label={say('Show')}
          value={filter}
          onChange={props.onFilter}
          options={[
            { value: '', label: say('All') },
            { value: 'on', label: say('On') },
            { value: 'paused', label: say('Off') },
            { value: 'archived', label: say('Removed') },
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
                  {say('Undo')}
                </button>
              )}
            </div>
          )}
        </div>
        {props.tools}
      </div>
      {!list ? (
        props.problem ? null : (
          <Skeleton />
        )
      ) : list.profiles.length === 0 ? (
        <NothingShown
          search={search}
          archived={filter === 'archived'}
          {...(addable ? { typed, onAdd: () => setEditing({ newName: typed }) } : {})}
        />
      ) : (
        <div className="manage-list" aria-busy={props.old}>
          <ProfileList label={say('Profiles')}>
            {list.profiles.map((profile) => (
              <ManagedRow
                key={profile.id}
                profile={profile}
                job={running.get(profile.id)}
                picture={props.pictures?.[profile.username]}
                extra={props.extra?.(profile)}
                held={props.held?.(profile)}
                choosing={props.choosing}
                changes={changes}
                now={now}
                onOpen={() => setEditing(profile)}
              />
            ))}
          </ProfileList>
        </div>
      )}
      {next && (
        <div ref={end} className="manage-more">
          <Button onClick={props.more} disabled={props.loading}>
            {say('Show more ({shown} / {all})', { shown: count(shown), all: count(list?.total ?? 0) })}
          </Button>
        </div>
      )}
      <Editor
        requests={requests}
        editing={editing}
        beside={props.beside}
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
