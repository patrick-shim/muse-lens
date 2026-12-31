import { useState } from 'react';
import {
  Button,
  ChoiceCards,
  Dialog,
  Empty,
  Facts,
  Icon,
  IconButton,
  Notice,
  PageHead,
  Panel,
  Photo,
  Select,
  SpeedList,
  Switch,
  TextField,
  ago,
  count,
  secondsPerPhoto,
  type Computer,
  situation,
} from '../../../../../ui/src';
import { APP_SETTINGS } from '../../../../../server/generated/app-settings';
import type { CaptionComputer, CaptionMode, CaptionOffer, CaptionSetup, CaptionsView, Command } from '../../shared/view';
import { ask, here } from '../parts/bridge';
import { useCaptionNews, useCommand, useSettled } from '../parts/hooks';
import { say } from '../../shared/words/say';

type Offers = readonly CaptionOffer[];

export function Captions({ captions, setup, offers = [], connected }: { captions: CaptionsView | undefined; setup: CaptionSetup | undefined; offers?: Offers | undefined; connected: boolean }) {
  const place = here();
  const [open, setOpen] = useState<number>();
  useCaptionNews(captions, setup, connected);
  if (!captions && connected && setup) return <First setup={setup} offers={offers} />;
  if (!captions)
    return (
      <main className="captions-page" data-screen="">
        <PageHead title={say('Which computer should write the captions?')} />
        <Panel>
          <Empty icon="sparkles" title={connected ? say('Looking for a way to write captions') : say('You can see this once the server is connected')} />
        </Panel>
      </main>
    );
  return <Ready captions={captions} offers={offers} place={place} open={open} setOpen={setOpen} />;
}

/** Computers that another app or the command line put into the setting. Photos go there once this is pressed. */
function Offered({ offers, locked }: { offers: Offers; locked: boolean }) {
  return offers.map(({ name, address, model, changed }) => {
    // The name of this computer is left out, as it is another one in each app.
    const called = name || (/^https?:\/\/(127\.0\.0\.1|\[::1\])[:/]/.test(address) ? here() : address);
    return (
      <Notice
        key={address}
        icon="monitor"
        title={changed ? say('Use another model for captions? ({name})', { name: called }) : say('Use this computer for captions, too? ({name})', { name: called })}
        actions={
          <>
            <Button tone="primary" disabled={locked} onClick={() => ask({ type: 'caption-accept', address, model })}>
              {changed ? say('Use this model') : say('Use it and allow sending photos')}
            </Button>
            <Button disabled={locked} onClick={() => ask({ type: 'caption-decline', address })}>
              {say('Do not use it')}
            </Button>
          </>
        }
      >
        {say('This is from the settings of the server. {until} Address {address}, model {model}', { until: changed ? say('Until then the current model continues.') : say('No photos are sent before you allow it.'), address, model })}
      </Notice>
    );
  });
}

/** The first setup: one press where all is there, and else what is missing. */
function First({ setup: { state, models }, offers }: { setup: CaptionSetup; offers: Offers }) {
  const [wish, setModel] = useState<string>();
  const { busy, run } = useCommand();
  const [other, setOther] = useState(false);
  const model = wish && models.includes(wish) ? wish : models[0];
  const words = state === 'ready' ? undefined : situation(state);
  return (
    <main className="captions-page" data-screen="">
      <PageHead title={say('Which computer should write the captions?')} lead={say('For each saved photo, AI writes a short text about what it shows.')} />
      <Offered offers={offers} locked={busy} />
      <Panel>
        <Empty icon={words ? 'server' : 'sparkles'} title={words?.title ?? say('This computer can start right away')}>
          <p>{words ? (words.youCan ?? words.doing) : say('Photos do not leave this computer. Even if you close the app, the captions that are left are written.')}</p>
          {!words && models.length > 1 && (
            <Select label={say('Model')} value={model ?? models[0]!} onChange={setModel} options={models.map((name, i) => ({ value: name, label: i === 0 ? say('{name} (recommended)', { name }) : name }))} />
          )}
          {!words && models.length === 1 && <p className="sui-small sui-muted">{say('Model: {model}', { model: models[0]! })}</p>}
          <div className="caption-first">
            {words ? (
              <Button tone="primary" icon="refresh-cw" disabled={busy} onClick={() => run({ type: 'caption-refresh' })}>
                {busy ? say('Searching') : say('Search again')}
              </Button>
            ) : (
              <Button tone="primary" icon="sparkles" disabled={busy} onClick={() => model && run({ type: 'caption-setup', model })}>
                {busy ? say('Getting ready') : say('Start writing captions')}
              </Button>
            )}
            {state !== 'captions_no_server' && state !== 'files_unreadable' && (
              <Button icon="plus" disabled={busy} onClick={() => setOther(true)}>
                {say('Start with another computer')}
              </Button>
            )}
          </div>
        </Empty>
      </Panel>
      <Dialog open={other} title={say('Add a computer')} onClose={() => setOther(false)}>
        {other && <Edit computer={NEW} locked={busy} onDone={() => setOther(false)} />}
      </Dialog>
    </main>
  );
}
const NEW: CaptionComputer = { slot: 0, name: '', detail: '', own: false, address: '', model: '', saved: false, removable: false, state: 'unknown', status: '' };

function Ready({ captions, offers, place, open, setOpen }: { captions: CaptionsView; offers: Offers; place: string; open: number | undefined; setOpen: (slot?: number) => void }) {
  const saved = captions.computers.filter((c) => c.saved);
  const free = captions.computers.find((c) => !c.saved);
  const { mode } = captions;
  const byPlace = [...saved].sort((a, b) => (a.place ?? 9) - (b.place ?? 9) || a.slot - b.slot).map((c) => String(c.slot));
  const choose = (next: CaptionMode, order: string[]) => ask({ type: 'caption-choice', mode: next, order: next === 'chosen' ? order.map(Number) : [] });
  const [order, setOrder] = useSettled(byPlace, (ids) => choose('chosen', ids.filter((id) => mode !== 'chosen' || used.has(id))));
  const used = new Set(saved.filter((c) => c.state !== 'left_out').map((c) => String(c.slot)));
  const slowest = Math.max(0, ...saved.map((c) => c.seconds ?? 0));
  const scale = Math.max(10, Math.ceil((slowest * 1.2) / 5) * 5, captions.limit === null ? 0 : captions.limit + 2);
  const [limit, setLimit] = useSettled(captions.limit ?? scale, (seconds) => ask({ type: 'caption-limit', seconds: seconds >= scale ? null : seconds }));
  const rows: Computer[] = order.flatMap((id) => {
    const c = saved.find((other) => String(other.slot) === id);
    if (!c) return [];
    return [
      {
        id,
        name: c.name,
        detail: c.detail,
        icon: c.own ? 'laptop' : /\uc11c\ubc84|server|docker|nas/i.test(c.name) ? 'server' : 'monitor',
        seconds: c.seconds,
        state: c.state,
        photo: captions.now?.slot === c.slot ? captions.now.src : undefined,
        note: c.status,
        end: (
          <>
            {mode === 'chosen' && (
              <Switch
                label={say('Use {name}', { name: c.name })}
                checked={used.has(id)}
                disabled={used.has(id) && used.size === 1}
                onChange={(on) => choose('chosen', order.filter((other) => (other === id ? on : used.has(other))))}
              />
            )}
            <IconButton icon="ellipsis" label={say('Change {name}', { name: c.name })} onClick={() => setOpen(c.slot)} />
          </>
        ),
      },
    ];
  });
  const editing = captions.computers.find((c) => c.slot === open);
  return (
    <main className="captions-page" data-screen="">
      <PageHead
        title={say('Which computer should write the captions?')}
        lead={saved.length ? say('{count} computer that can write captions was found.{more}|{count} computers that can write captions were found.{more}', { count: count(saved.length), more: free ? '' : say(' Up to three can be used, so remove one to add another.') }) : say('No computer writes captions yet. Add one, and the saved photos get captions.')}
      >
        <Button icon="plus" disabled={captions.locked || !free} title={free ? undefined : say('Up to three can be used')} onClick={() => free && setOpen(free.slot)}>
          {say('Add a computer')}
        </Button>
      </PageHead>
      <Offered offers={offers} locked={captions.locked} />
      {captions.halted && (
        <Notice tone="warn" icon={captions.halted === 'captions_not_started' ? 'triangle-alert' : 'server'} title={situation(captions.halted).title}>
          {`${situation(captions.halted).doing} ${situation(captions.halted).youCan ?? ''}`}
        </Notice>
      )}
      {captions.stuck && !captions.halted && (
        <Notice tone="warn" title={say('No computer can write captions now')}>
          {say('Check that the computers are on. Once one is reached again, the captions that are left are written by themselves.')}
        </Notice>
      )}
      <ChoiceCards<CaptionMode>
        label={say('How to choose the computer for captions')}
        value={mode}
        onChange={(next) => choose(next, order)}
        options={[
          { value: 'auto', icon: 'wand-sparkles', title: say('Automatic'), text: say('It uses {place} first and passes on to another computer when that is slow', { place }), recommended: true },
          { value: 'own', icon: 'laptop', title: say('Only {place}', { place }), text: say('Photos are not sent to another computer, even when it is slow') },
          { value: 'chosen', icon: 'hand', title: say('Choose myself'), text: say('Always only the computers you set') },
        ]}
      />
      {saved.length > 0 && (
        <Panel className="speeds">
          <p className="sui-small sui-muted">
            {saved.length > 1 ? say('The computers at the top are used first. Drag them to change the order.') : say('Once you add another computer, you can set the order.')}
          </p>
          <IconButton icon="refresh-cw" label={say('Check the computers again')} disabled={captions.locked} onClick={() => ask({ type: 'caption-check' })} />
          <SpeedList
            computers={rows}
            scale={scale}
            limit={limit}
            limitText={(seconds) => (seconds >= scale ? say('Automatic, even when slow') : say('Pass on when slower than {seconds} sec', { seconds }))}
            {...(captions.locked ? {} : { onLimit: setLimit })}
            {...(captions.locked ? {} : { onOrder: setOrder })}
          />
        </Panel>
      )}
      {saved.length > 0 && (
        <p className="promise">
          <span>
            <Icon name="check" />
          </span>
          {say('If only {place} is left, it continues even when slow. If there is no computer at all, captions wait and continue once one is back.', { place })}
        </p>
      )}
      <Written captions={captions} />
      <GivenUp captions={captions} />
      <Dialog open={!!editing} title={editing?.saved ? editing.name : say('Add a computer')} onClose={() => setOpen()}>
        {editing && <Edit key={`${editing.slot} ${editing.saved}`} computer={editing} locked={captions.locked} onDone={() => setOpen()} />}
      </Dialog>
    </main>
  );
}

/** What was written last, and how much there still is. */
function Written({ captions: { waiting, today, last, now } }: { captions: CaptionsView }) {
  if (waiting === undefined && last.length === 0 && !now) return null;
  return (
    <Panel className="written">
      <div>
        <h2>{say('Captions written')}</h2>
        <Facts
          way="numbers"
          facts={[
            ...(waiting === undefined ? [] : [{ label: say('Photos left'), value: say('{photos}', { photos: count(waiting) }) }]),
            ...(today === undefined ? [] : [{ label: say('Captions today'), value: say('{photos}', { photos: count(today) }) }]),
          ]}
        />
      </div>
      <ul aria-label={say('Last caption')}>
        {now && (
          <li data-now="">
            <Photo src={now.src} icon="sparkles" />
            <div>
              <p>{now.text || say('Looking at the photo')}</p>
              <span>{say('{computer} is writing', { computer: now.computer })}</span>
            </div>
          </li>
        )}
        {last.map((entry) => (
          <li key={entry.id}>
            <Photo src={entry.src} icon="sparkles" />
            <div>
              <p title={entry.text}>{entry.text}</p>
              <span>
                {ago(new Date(entry.at))} · {entry.computer} · {secondsPerPhoto(entry.seconds)}
              </span>
            </div>
          </li>
        ))}
        {!now && last.length === 0 && <li className="sui-muted">{say('This computer has written no caption yet.')}</li>}
      </ul>
    </Panel>
  );
}

const FIRST = 6;

/** The photos that only the owner can help, each with its reason. */
function GivenUp({ captions: { given_up: photos, given_up_total: total, retrying } }: { captions: CaptionsView }) {
  const [all, setAll] = useState(false);
  if (total === 0) return null;
  return (
    <Panel className="written">
      <div>
        <h2>{say('Photos that got no caption')}</h2>
        <Facts way="numbers" facts={[{ label: say('Photos'), value: say('{photos}', { photos: count(total) }) }]} />
        <p className="sui-small sui-muted">{say('The photos are safe. Other photos still get their captions.')}</p>
        <Button icon="refresh-cw" disabled={retrying} onClick={() => ask({ type: 'caption-retry', photos: null })}>
          {retrying ? say('It tries again soon') : say('Try all again')}
        </Button>
      </div>
      <ul aria-label={say('Photos that got no caption')}>
        {(all ? photos : photos.slice(0, FIRST)).map((photo) => (
          <li key={photo.id}>
            <Photo src={photo.src} />
            <div>
              <p title={photo.text || undefined}>{photo.reason}</p>
              <span>
                {say('Photo {id} · {ago}', { id: photo.id, ago: ago(new Date(photo.at)) })}
              </span>
            </div>
            <IconButton icon="refresh-cw" label={say('Try photo {id} again', { id: photo.id })} disabled={retrying} onClick={() => ask({ type: 'caption-retry', photos: [photo.id] })} />
          </li>
        ))}
        {!all && photos.length > FIRST && (
          <li>
            <Button onClick={() => setAll(true)}>{say('Show {photos} more', { photos: count(photos.length - FIRST) })}</Button>
          </li>
        )}
      </ul>
    </Panel>
  );
}

function Edit({ computer, locked, onDone }: { computer: CaptionComputer; locked: boolean; onDone: () => void }) {
  const [name, setName] = useState(computer.saved && computer.name !== computer.address ? computer.name : '');
  const [address, setAddress] = useState(computer.address);
  const [model, setModel] = useState(computer.model);
  const complete = /^https?:\/\/\S+$/.test(address.trim()) && /^\S{1,128}$/.test(model.trim());
  const moved = address.trim() !== computer.address || model.trim() !== computer.model;
  const send = (command: Command) => ask(command);
  return (
    <form
      className="enroll"
      onSubmit={(event) => {
        event.preventDefault();
        const to = address.trim();
        if (moved || !computer.saved) send({ type: 'caption-save', slot: computer.slot, address: to, model: model.trim() });
        if (name.trim() && name.trim() !== computer.name) send({ type: 'caption-name', address: to.replace(/\/+$/, ''), name: name.trim() });
        onDone();
      }}
    >
      <p className="sui-muted">{say('When you save, the original photos to be captioned are sent to the computer you enter here. Enter only a computer that you manage yourself.')}</p>
      {computer.saved && computer.status && <p className="sui-small sui-muted">{say('Present state: {state}', { state: computer.status })}</p>}
      <TextField label={say('Name')} note={say('Any name that you recognize, such as Study PC')} maxLength={40} value={name} onChange={(e) => setName(e.target.value)} />
      <TextField label={say('Address')} value={address} placeholder={APP_SETTINGS.ollama_address.default} autoComplete="off" spellCheck={false} onChange={(e) => setAddress(e.target.value)} />
      <TextField label={say('Model')} value={model} autoComplete="off" spellCheck={false} onChange={(e) => setModel(e.target.value)} />
      <div className="enroll-end">
        {computer.removable && (
          <Button
            tone="danger"
            disabled={locked}
            onClick={() => {
              send({ type: 'caption-remove', slot: computer.slot });
              onDone();
            }}
          >
            {say('Remove from the list')}
          </Button>
        )}
        <Button tone="primary" type="submit" disabled={!complete || locked}>
          {computer.saved && !moved ? say('Save') : say('Save and allow sending photos')}
        </Button>
      </div>
    </form>
  );
}
