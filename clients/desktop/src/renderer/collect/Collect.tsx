import { useState, type ReactNode } from 'react';
import {
  Avatar,
  Button,
  Empty,
  Facts,
  Icon,
  Notice,
  PageHead,
  Panel,
  PhotoTiles,
  Picker,
  Pipeline,
  ProgressBar,
  useNow,
} from '../../../../../ui/src';
import { collecting, offered, opening, type Line, type ScreenFact, type ScreenNotice } from '../../shared/collecting';
import { besideEachOther } from '../../shared/computers';
import { beginTitle, mainAction } from '../../shared/presentation';
import type { AppView, EngineView, Run } from '../../shared/view';
import { BrowserSlot } from './BrowserSlot';
import { photoOnPage } from './browser-slot';
import { CaptionUse } from '../captions/CaptionUse';
import { Computers } from './Computers';
import { FirstSteps } from '../connecting/FirstSteps';
import { ask, keysOf } from '../parts/bridge';
import { Finished, Opened } from './Finished';
import { NowPhoto, Rest } from './NowPhoto';
import { Resting } from './Resting';
import { Strip } from './Strip';
import { useRoomy, type Place } from '../parts/hooks';
import { say } from '../../shared/words/say';

type Go = (to: Place) => void;

/** What it says stands in shared/collecting.ts. */
export function Collect({ view, go }: { view: AppView; go: Go }) {
  const { run, engine } = view;
  const { photos } = engine;
  const [open, setOpen] = useState<string>();
  const now = useNow(1000, run.state === 'working' || run.until !== undefined);
  const { who, everyone, face, nothing, signIn, pause, way, writing, title, lead, notices, canStop, canSkip, canBegin, rest, bar, ribbon, facts, page, pageDoing } = collecting(view, now);
  const main = mainAction(view);
  // While it goes on, news stands below the ribbon: what is looked at above it stays where it is.
  const under = !!way && !rest && run.state !== 'needs_you';
  const roomy = useRoomy() && !rest && (under || notices.length === 0);
  const told = notices.map((notice) => <Told key={notice.key} notice={notice} go={go} />);
  const computers = besideEachOther(view.computers);
  const toProfiles = () => go('new-profile');

  return (
    <main className="collect" data-screen="still" data-way={way ? (roomy ? 'tall' : 'low') : undefined}>
      {computers.length > 0 && <Computers computers={computers} />}
      <PageHead
        before={
          nothing ? undefined : everyone ? (
            <span className="everyone" aria-hidden="true">
              <Icon name="users" />
            </span>
          ) : (
            <Avatar name={who} {...(face ? { src: face } : {})} size={68} />
          )
        }
        title={title}
        name={everyone ? undefined : who}
        lead={typeof lead === 'string' ? lead : <Doing lines={lead} />}
      >
        <CaptionUse engine={engine} onOpen={() => go('captions')} />
        {canStop && (
          <Button icon="square" disabled={run.step === 'stop' || engine.switching} title={say('Stop and choose another profile. This one can continue later.')} onClick={() => ask({ type: 'stop' })}>
            {say('Stop')}
          </Button>
        )}
        {canSkip && (
          <Button icon="play" disabled={view.speed?.busy ?? false} title={say('Collect without rest only until the next collecting hours begin. The amount for a day stays the same.')} onClick={() => ask({ type: 'free', until: 'once' })}>
            {say('Collect now, just this once')}
          </Button>
        )}
        {canBegin && (
          <Button icon="play" disabled={view.speed?.busy ?? false} title={beginTitle()} onClick={() => ask({ type: 'begin-now' })}>
            {say('Start now')}
          </Button>
        )}
        {main && (
          <Button tone="primary" icon={main.icon} disabled={main.off} title={`${main.label} (${keysOf(main.icon === 'pause' ? '.' : 'Enter')})`} onClick={() => ask(main.command)}>
            {main.label}
          </Button>
        )}
      </PageHead>

      {way && <ProgressBar {...bar} />}
      {rest && <Resting rest={rest} />}
      {!under && told}
      {nothing && ['needs_code', 'connected'].includes(engine.connection) && <FirstSteps view={view} go={go} />}
      {nothing && engine.connection === 'checking' && (
        <Empty icon="server" title={say('Connecting to the server')}>
          <p>{say('The profiles appear here once it is connected.')}</p>
        </Empty>
      )}

      {way && (
        <div className="way">
          {facts && <FactsLine facts={facts} onSkipped={() => go('history')} />}
          <Pipeline size={roomy ? 'tall' : 'low'} {...ribbon} photos={photos.flow} origin={photoOnPage} />
        </div>
      )}
      {under && told}

      {!nothing && (
        <div className="below" data-wide={signIn || !way ? '' : undefined}>
          {signIn || (way && engine.instagram === 'watch') ? (
            <Panel
              className="page"
              title={
                <>
                  <Icon name={signIn ? 'hand' : 'lock'} />
                  {say('Instagram page')}
                  <span>{page}</span>
                </>
              }
              action={<PageUse engine={engine}>{!signIn && <PageDoing words={pageDoing} still={!!pause} />}</PageUse>}
            >
              {engine.pageOpen ? <BrowserSlot /> : <Opening run={run} engine={engine} who={who} />}
            </Panel>
          ) : (
            <Panel title={say('Recently saved photos')} className="latest">
              {photos.latest.length > 0 ? (
                <PhotoTiles label={say('Latest photos of {who}: {photos}', { who, photos: photos.latest.length })} photos={photos.latest} />
              ) : (
                <Empty icon="images" title={say('There are no photos to show yet')}>
                  <p>{say('New photos appear here as soon as they are saved.')}</p>
                </Empty>
              )}
            </Panel>
          )}
          {way && (pause && !writing ? <Rest from={pause.from} until={pause.until} now={now} /> : <NowPhoto view={view} />)}
          {way && <Finished photos={photos.finished} onOpen={setOpen} />}
          {way ? <Strip view={view} told={computers.length > 0} onProfiles={toProfiles} /> : <Profiles view={view} onProfiles={toProfiles} />}
          {way && open && <Opened photos={photos.finished} id={open} onOpen={setOpen} onClose={() => setOpen(undefined)} />}
        </div>
      )}
    </main>
  );
}

/**
 * What goes on, and under it what is known besides. Both keep their rows whatever they say, or
 * everything below them would move up and down with each step. What is cut is in the title.
 */
function Doing({ lines }: { lines: readonly Line[] }) {
  const main = lines.filter(({ as }) => as === 'now' || as === 'resting' || as === 'next');
  // Why it was refused counts more than how far it is.
  const more = [...lines.filter(({ as }) => as === 'refused'), ...lines.filter(({ as }) => as === 'text')];
  return (
    <span className="doing">
      {[main, more].map((row, index) => (
        <span key={index} title={row.map(({ words }) => words).join(' ')}>
          {row.map(({ as, words }) =>
            as === 'now' || as === 'resting' ? (
              <b key={words} data-resting={as === 'resting' ? '' : undefined}>
                {words}
              </b>
            ) : (
              <span key={words}>{words}</span>
            ),
          )}
        </span>
      ))}
    </span>
  );
}

function Told({ notice: { tone, icon, title, words, action }, go }: { notice: ScreenNotice; go: Go }) {
  const press = action && (() => (typeof action.does === 'string' ? go(action.does) : ask(action.does)));
  return (
    <Notice tone={tone} icon={icon} title={title} {...(action ? { actions: <Button onClick={press}>{action.label}</Button> } : {})}>
      {words}
    </Notice>
  );
}

/** Lends the page to the owner, and takes it back. */
function PageUse({ engine: { byHand, instagram }, children }: { engine: EngineView; children: ReactNode }) {
  return (
    <span className="page-use">
      {byHand === 'soon' ? <span className="page-doing">{say('It opens after the current photo is finished')}</span> : children}
      {byHand ? (
        <Button {...(byHand === 'open' ? { icon: 'check' as const } : {})} onClick={() => ask({ type: 'close-instagram' })}>
          {byHand === 'open' ? say('Done with the page') : say('Do not open')}
        </Button>
      ) : (
        instagram !== 'away' && (
          <Button icon="hand" title={say('Pause collecting for a moment, to click and type on this page yourself.')} onClick={() => ask({ type: 'open-instagram' })}>
            <span className="page-use-words">{say('Open it yourself')}</span>
          </Button>
        )
      )}
    </span>
  );
}

function PageDoing({ words, still }: { words: string | undefined; still: boolean }) {
  return (
    <span className="page-doing" title={say('You can only look. Clicks do nothing, so that collecting is not disturbed.')} data-live={words && !still ? '' : undefined}>
      {words ? <b key={words}>{words}</b> : say('View only')}
    </span>
  );
}

/** Before the page is there, its place says what is waited for. */
function Opening({ run, engine, who }: { run: Run; engine: EngineView; who: string }) {
  return (
    <ol className="opening" aria-label={say('Starting')}>
      {opening(run, engine, who).map(({ words, state }, index) => (
        <li key={index} data-state={state}>
          <span aria-hidden="true">{state === 'done' ? <Icon name="check" /> : index + 1}</span>
          {words}
        </li>
      ))}
    </ol>
  );
}

function Profiles({ view: { engine }, onProfiles }: { view: AppView; onProfiles: () => void }) {
  const add = (
    <Button tone="quiet" icon="plus" onClick={onProfiles}>
      {say('Add a profile')}
    </Button>
  );
  return (
    <Panel title={say('Profile')} className="next" action={add}>
      <Picker
        label={say('Profile')}
        items={offered(engine)}
        value={engine.selected}
        locked={engine.switching ? say('The current work is being put aside.') : undefined}
        onPick={(name) => ask(name ? { type: 'select-profile', name } : { type: 'all-profiles' })}
      />
    </Panel>
  );
}

function FactsLine({ facts, onSkipped }: { facts: readonly ScreenFact[]; onSkipped: () => void }) {
  return <Facts way="line" className="facts" facts={facts.map(({ skipped, ...fact }) => (skipped ? { ...fact, value: <button onClick={onSkipped}>{fact.value}</button> } : fact))} />;
}
