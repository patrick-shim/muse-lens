// What the owner types about a profile, and how it is saved.
import { useRef, useState, type FormEvent, type ReactNode } from 'react';
import type { Profile, ProfilePriority } from '../../../../server/generated/web-v1';
import type { Problem, ProfileRequests } from '../requests';
import { accountName, asProblem, labelOf, nameTrouble } from './words';
import { say } from '../../words/say';

/** An open profile, or a new one with the name to start from. */
export type Editing = Profile | { newName: string };
const isNew = (editing: Editing): editing is { newName: string } => 'newName' in editing;

export type EditorProps = {
  requests: ProfileRequests;
  editing: Editing | undefined;
  beside?: ((profile: Profile) => ReactNode) | undefined;
  onClose: () => void;
  /** `close` is false when the form of this answer is no longer the open one. */
  onSaved: (profile: Profile, message: string, close: boolean, undo: boolean) => void;
  /** A refusal that arrived after its form was closed. */
  onLost: (name: string, problem: Problem) => void;
  onChanged: (profile: Profile) => void;
  onRestore: (profile: Profile) => void;
};

export function useProfileForm({
  requests,
  editing,
  onSaved,
  onLost,
  onChanged,
}: Omit<EditorProps, 'onClose' | 'onRestore' | 'beside'>) {
  /** The profile the form was filled from, or nothing for a new one. */
  const [base, setBase] = useState<Profile>();
  const [username, setUsername] = useState('');
  const [folder, setFolder] = useState<string>();
  const [priority, setPriority] = useState<ProfilePriority>('normal');
  const [problem, setProblem] = useState<Problem>();
  const [saving, setSaving] = useState(false);
  const [removing, setRemoving] = useState(false);
  /** The form was sent, so what is typed is meant to be whole. */
  const [sent, setSent] = useState(false);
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
      setSent(false);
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
    setSent(true);
    if (nameTrouble(username, true)) return;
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
            ? say('{name} was added. It is collected from the next start of a collection on.', { name: labelOf(profile) })
            : say('{name} was added, but its priority could not be saved. Choose it again in the list.', { name: labelOf(profile) }),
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
      (profile) => say('{name} was saved. It counts from the next collection on.', { name: labelOf(profile) }),
    );
  };
  const remove = () =>
    void run(
      () => requests.change('POST', `/${base!.id}/archive`, { version: base!.version }),
      (profile) => say('{name} was removed. Its photos and records stay as they are.', { name: labelOf(profile) }),
      true,
    );

  return {
    base,
    creating,
    archived,
    username,
    setUsername,
    nameTrouble: nameTrouble(username, sent),
    folder: folderValue,
    setFolder,
    priority,
    setPriority,
    problem,
    saving,
    removing,
    setRemoving,
    save,
    remove,
  };
}
