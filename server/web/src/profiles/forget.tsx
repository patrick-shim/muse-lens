// Takes a removed profile off the list for good. Its photos and what was collected stay.
import { useState } from 'react';
import { Button, Notice, isProblem, type Problem } from 'muselens-ui';
import type { Profile, ProfileDeletion, ProfilesDeleted } from '../../../generated/web-v1';
import { change } from '../base/api';
import { address, go } from '../base/place';
import { Refused } from '../base/reading';
import { SCREENS } from '../frame/screens';
import { say } from '../words/say';

function useForget({ id, version }: Profile, done: () => void) {
  const [plan, setPlan] = useState<ProfileDeletion>();
  const [refused, setRefused] = useState<Problem>();
  const [busy, setBusy] = useState(false);
  const send = async <T,>(path: string, then: (answer: T) => void) => {
    setBusy(true);
    setRefused(undefined);
    try {
      then(await change<T>('POST', `/web/v1/profiles/delete${path}`, { profiles: [{ id, row_version: version }] }));
    } catch (error) {
      if (!isProblem(error)) throw error;
      setRefused(error);
    } finally {
      setBusy(false);
    }
  };
  return {
    plan,
    refused,
    busy,
    look: () => void send<ProfileDeletion>('/plan', setPlan),
    leave: () => setPlan(undefined),
    forget: () => void send<ProfilesDeleted>('', done),
  };
}

export function Forget({ profile, onDone }: { profile: Profile; onDone: () => void }) {
  const { plan, refused, busy, look, leave, forget } = useForget(profile, () => {
    go(address(SCREENS.profiles.path), { replace: true, still: true });
    onDone();
  });
  return (
    <>
      <Button tone="danger" disabled={busy} onClick={look}>
        {say('Delete from this list')}
      </Button>
      <Refused problem={refused} />
      {plan &&
        (plan.can_delete ? (
          <Notice
            tone="warn"
            title={say('Delete {name} from the list?', { name: profile.username })}
            actions={
              <>
                <Button tone="primary" disabled={busy} onClick={forget}>
                  {say('Delete')}
                </Button>
                <Button onClick={leave}>{say('Cancel')}</Button>
              </>
            }
          >
            {say('Its photos and the records of its posts stay. To collect it again, add it as a new profile.')}
          </Notice>
        ) : (
          <Notice tone="warn" title={say('A collection of it has not ended yet')} actions={<Button onClick={leave}>{say('Close')}</Button>}>
            {say('End it under Collections first.')}
          </Notice>
        ))}
    </>
  );
}
