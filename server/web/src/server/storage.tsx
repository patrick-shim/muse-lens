// Where photos are kept. A place is made once, when the server is installed, so the form for
// another one stands apart.
import { useState } from 'react';
import { Button, Dialog, Empty, Facts, Panel, Select, SettingRow, Skeleton, Status, Switch, TextField, ago, inEachLanguage, type Tone } from 'muselens-ui';
import type { ArchiveRecord, Storage } from '../../../generated/web-v1';
import { GoButton } from '../base/link';
import { useKept } from '../base/kept';
import { NotRead, Refused } from '../base/reading';
import { leadsTo } from '../frame/screens';
import { say } from '../words/say';

const CHECKED: Readonly<Record<string, { tone: Tone | 'off'; label: string }>> = inEachLanguage(() => ({
  healthy: { tone: 'ok', label: say('Works') },
  unverified: { tone: 'warn', label: say('Not checked yet') },
  unavailable: { tone: 'bad', label: say('Cannot be used') },
}));
const UUID = /^[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$/i;
type Wanted = { location_key: string; archive_uuid: string; enabled: boolean };

function Register({ storage, open, busy, onClose, onSend }: { storage: Storage; open: boolean; busy: boolean; onClose: () => void; onSend: (wanted: Wanted) => void }) {
  const [location, setLocation] = useState(storage.locations[0]?.location_key ?? '');
  const [number, setNumber] = useState('');
  const [enabled, setEnabled] = useState(true);
  const right = UUID.test(number.trim());
  return (
    <Dialog
      open={open}
      title={say('Register a place')}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose}>{say('Cancel')}</Button>
          <Button tone="primary" disabled={busy || !right || !location} onClick={() => onSend({ location_key: location, archive_uuid: number.trim().toLowerCase(), enabled })}>
            {say('Register')}
          </Button>
        </>
      }
    >
      <p className="sui-muted">{say('Only needed after moving the photos to another NAS or folder. The folder has a file with its number in it.')}</p>
      <Select label={say('Place')} value={location} onChange={setLocation} options={storage.locations.map(({ location_key, display_name }) => ({ value: location_key, label: display_name }))} />
      <TextField
        label={say('Number of the storage')}
        value={number}
        spellCheck={false}
        autoCapitalize="none"
        placeholder="00000000-0000-0000-0000-000000000000"
        {...(number && !right && { problem: say('It has 32 digits and letters in five groups.') })}
        onChange={(event) => setNumber(event.target.value)}
      />
      <SettingRow title={say('Save new photos there')}>
        <Switch label={say('Save new photos there')} checked={enabled} onChange={setEnabled} />
      </SettingRow>
    </Dialog>
  );
}

function Archive({ one, busy, now, onUse }: { one: ArchiveRecord; busy: boolean; now: Date; onUse: (use: boolean) => void }) {
  const [asks, setAsks] = useState(false);
  const checked = CHECKED[one.verification_status] ?? { tone: 'off' as const, label: one.verification_status };
  const name = one.location_name ?? one.storage_location_key;
  return (
    <Panel title={name} action={<Status tone={one.enabled ? checked.tone : 'off'}>{one.enabled ? checked.label : say('Not used')}</Status>}>
      <Facts
        way="rows"
        facts={[
          { label: say('Checked'), value: one.last_verified_at ? ago(new Date(one.last_verified_at), now) : say('Never') },
          { label: say('Number'), value: one.archive_uuid },
          { label: say('Changed'), value: say('{when} by {who}', { when: ago(new Date(one.updated_at), now), who: one.updated_by }) },
        ]}
      />
      <SettingRow title={say('Save new photos here')} note={say('Turned off, collections wait. Photos that are there stay and can be seen.')}>
        <Switch label={say('Save new photos here')} checked={one.enabled} disabled={busy} onChange={(use) => (use ? onUse(true) : setAsks(true))} />
      </SettingRow>
      <Dialog
        open={asks}
        title={say('Save no more photos on {name}?', { name })}
        onClose={() => setAsks(false)}
        footer={
          <>
            <Button onClick={() => setAsks(false)}>{say('Leave it on')}</Button>
            <Button
              tone="primary"
              onClick={() => {
                setAsks(false);
                onUse(false);
              }}
            >
              {say('Turn it off')}
            </Button>
          </>
        }
      >
        <p>{say('Collections that save there wait until you turn it on again. To restart the NAS for a while, use Maintenance instead.')}</p>
      </Dialog>
    </Panel>
  );
}

export function StorageView({ now }: { now: Date }) {
  const { facts, problem, refused, busy, read, send } = useKept<Storage>('/web/v1/storage');
  const [adding, setAdding] = useState(false);
  if (!facts) return problem ? <NotRead problem={problem} again={read} /> : <Skeleton height={240} />;
  const { archives, diagnostics } = facts;
  const register = (wanted: Wanted) => {
    setAdding(false);
    void send(wanted);
  };
  return (
    <>
      <NotRead problem={problem} again={read} />
      <Refused problem={refused} />
      <div className="web-halves">
        <div>
          {archives.length === 0 && (
            <Empty icon="hard-drive" title={say('No place for photos yet')}>
              <p>{say('The installation makes one. Without it nothing can be collected.')}</p>
            </Empty>
          )}
          {archives.map((one) => (
            <Archive
              key={one.storage_location_key}
              one={one}
              busy={busy}
              now={now}
              onUse={(enabled) => void send({ location_key: one.storage_location_key, archive_uuid: one.archive_uuid, enabled })}
            />
          ))}
        </div>
        <div>
          <Panel
            title={say('Database')}
            action={<Status tone={diagnostics.encrypted_connection ? 'ok' : 'warn'}>{diagnostics.encrypted_connection ? say('Encrypted') : say('Not encrypted')}</Status>}
          >
            <Facts
              way="rows"
              facts={[
                { label: say('Version'), value: diagnostics.control_version },
                { label: say('Saving'), value: diagnostics.last_worker_contact ? say('The part that saves photos answered {when}', { when: ago(new Date(diagnostics.last_worker_contact), now) }) : say('The part that saves photos has not answered yet') },
              ]}
            />
          </Panel>
          <Panel title={say('More')}>
            <SettingRow title={say('NAS check')} note={say('Finds photos that were added, moved, deleted or damaged on the NAS.')}>
              <GoButton href={leadsTo('cleanup', 'nas')}>{say('Open')}</GoButton>
            </SettingRow>
            <SettingRow title={say('Another place')} note={say('After moving the photos to another NAS or folder.')}>
              <Button disabled={facts.locations.length === 0} onClick={() => setAdding(true)}>
                {say('Register')}
              </Button>
            </SettingRow>
          </Panel>
        </div>
      </div>
      <Register storage={facts} open={adding} busy={busy} onClose={() => setAdding(false)} onSend={register} />
    </>
  );
}
