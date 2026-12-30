// Narrows a list to one profile. There may be thousands, so they are looked for by name.
import { useState } from 'react';
import { Button, Dialog, IconButton, TextField, profileLabel } from 'muselens-ui';
import { useFoundProfiles } from '../frame/hooks';
import { say } from '../words/say';

export function ProfileChoice({ chosen, onPick }: { chosen: string | undefined; onPick: (profile: string | undefined) => void }) {
  const [open, setOpen] = useState(false);
  const [text, setText] = useState('');
  const found = useFoundProfiles(text.trim().replace(/^@/, '').toLowerCase());
  const pick = (name: string) => {
    setOpen(false);
    setText('');
    onPick(name);
  };
  return (
    <>
      <Button icon="users" aria-haspopup="dialog" onClick={() => setOpen(true)}>
        {chosen ?? say('All profiles')}
      </Button>
      {chosen && <IconButton icon="x" label={say('Show all profiles')} onClick={() => onPick(undefined)} />}
      <Dialog open={open} title={say('Choose a profile')} onClose={() => setOpen(false)}>
        <div className="frame-finder">
          <TextField
            label={say('Find a profile')}
            hideLabel
            autoFocus
            icon="search"
            placeholder={say('Name or folder')}
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            value={text}
            onChange={(event) => setText(event.target.value)}
            onKeyDown={(event) => event.key === 'Enter' && found[0] && pick(found[0].username)}
          />
          <div className="web-choices">
            {found.map(({ id, username, folder }) => (
              <Button key={id} tone="quiet" icon="user-round" onClick={() => pick(username)}>
                {profileLabel(username, folder)}
              </Button>
            ))}
          </div>
        </div>
      </Dialog>
    </>
  );
}
