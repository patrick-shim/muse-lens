// The profiles, as in the app. The address names the one that is open, so that the back button
// closes it and other screens can lead to it.
import { ManageProfiles, isProblem, type ProfileFilter, type useProfiles } from 'muselens-ui';
import { useEffect, useState } from 'react';
import type { Profile, RunningJob } from '../../../generated/web-v1';
import { profiles as requests } from '../base/api';
import { GoButton } from '../base/link';
import { address, back, go, held, type Place } from '../base/place';
import { SCREENS } from '../frame/screens';
import { say } from '../words/say';
import { Forget } from './forget';

const PATH = SCREENS.profiles.path;

function useNamed(name: string | null) {
  const [found, setFound] = useState<Profile>();
  useEffect(() => {
    if (!name || found?.username === name) return;
    let wanted = true;
    const look = async (state: string) => (await requests.page(new URLSearchParams({ q: name, ...(state && { state }) }))).profiles.find((one) => one.username === name);
    void look('')
      .then(async (one) => one ?? (await look('archived')))
      .then(
        (one) => wanted && setFound(one),
        (error: unknown) => {
          // The list says it when the server is away.
          if (!isProblem(error)) throw error;
        },
      );
    return () => void (wanted = false);
  }, [name, found]);
  return [found?.username === name ? found : undefined, setFound] as const;
}

export function ProfilesScreen({
  place,
  atHome,
  ...list
}: ReturnType<typeof useProfiles> & {
  place: Place;
  atHome: boolean;
  running: readonly RunningJob[] | undefined;
  now: Date;
  search: string;
  onSearch: (search: string) => void;
  filter: ProfileFilter;
  onFilter: (filter: ProfileFilter) => void;
}) {
  const name = place.query.get('profile');
  const [open, setOpen] = useNamed(name);
  return (
    <ManageProfiles
      {...list}
      requests={requests}
      opened={open}
      onOpened={(profile) => {
        if (profile) {
          setOpen(profile);
          go(address(PATH, { profile: profile.username }), { held: { opened: true }, still: true });
        } else if (name && held()['opened']) back();
        else if (name) go(PATH, { replace: true, still: true });
      }}
      beside={(profile) =>
        atHome && (
          <div className="web-beside">
            {profile.folder && (
              <GoButton icon="images" href={address(SCREENS.gallery.path, { view: 'all', folder: profile.folder })}>
                {say('Photos')}
              </GoButton>
            )}
            <GoButton icon="list-checks" href={address(SCREENS.collections.path, { view: 'history', profile: profile.username })}>
              {say('Collections')}
            </GoButton>
            {profile.state === 'archived' && <Forget profile={profile} onDone={() => list.read(true)} />}
          </div>
        )
      }
    />
  );
}
