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
import { mainAction } from '../../shared/presentation';
import type { AppView, EngineView, Run } from '../../shared/view';
import { BrowserSlot } from './BrowserSlot';
import { CaptionUse } from '../captions/CaptionUse';
import { Computers } from './Computers';
import { FirstSteps } from '../connecting/FirstSteps';
import { ask, keysOf } from '../parts/bridge';
import { Finished, Opened } from './Finished';
import { NowPhoto, Rest } from './NowPhoto';
import { Resting } from './Resting';
import { Strip } from './Strip';
import { useRoomy, type Place } from '../parts/hooks';

type Go = (to: Place) => void;

/** What it says stands in shared/collecting.ts. */
export function Collect({ view, go }: { view: AppView; go: Go }) {
  const { run, engine } = view;
  const { photos } = engine;
  const [open, setOpen] = useState<string>();
  const now = useNow(1000, run.state === 'working' || run.until !== undefined);
  const { who, everyone, face, nothing, signIn, pause, way, writing, title, lead, notices, canStop, canSkip, rest, bar, ribbon, facts, page, pageDoing } = collecting(view, now);
  const main = mainAction(view);
  const roomy = useRoomy() && notices.length === 0 && !rest;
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
          <Button icon="square" disabled={run.step === 'stop' || engine.switching} title="멈추고 다른 프로필을 고릅니다. 나중에 이어서 받을 수 있습니다." onClick={() => ask({ type: 'stop' })}>
            중지
          </Button>
        )}
        {canSkip && (
          <Button icon="play" disabled={view.speed?.busy ?? false} title="다음 받는 시간이 시작될 때까지만 쉬지 않고 받습니다. 하루에 받는 양은 그대로입니다." onClick={() => ask({ type: 'free', until: 'once' })}>
            이번 한 번만 지금 받기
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
      {notices.map((notice) => (
        <Told key={notice.key} notice={notice} go={go} />
      ))}
      {nothing && ['needs_code', 'connected'].includes(engine.connection) && <FirstSteps view={view} go={go} />}
      {nothing && engine.connection === 'checking' && (
        <Empty icon="server" title="서버에 연결하는 중입니다">
          <p>연결되면 프로필이 여기에 보입니다.</p>
        </Empty>
      )}

      {way && (
        <div className="way">
          {facts && <FactsLine facts={facts} onSkipped={() => go('history')} />}
          <Pipeline size={roomy ? 'tall' : 'low'} {...ribbon} photos={photos.flow} />
        </div>
      )}

      {!nothing && (
        <div className="below" data-wide={signIn || !way ? '' : undefined}>
          {signIn || (way && engine.instagram === 'watch') ? (
            <Panel
              className="page"
              title={
                <>
                  <Icon name={signIn ? 'hand' : 'lock'} />
                  인스타그램 화면
                  <span>{page}</span>
                </>
              }
              action={<PageUse engine={engine}>{!signIn && <PageDoing words={pageDoing} still={!!pause} />}</PageUse>}
            >
              {engine.pageOpen ? <BrowserSlot /> : <Opening run={run} engine={engine} who={who} />}
            </Panel>
          ) : (
            <Panel title="최근에 저장한 사진" className="latest">
              {photos.latest.length > 0 ? (
                <PhotoTiles label={`${who}의 최근 사진 ${photos.latest.length}장`} photos={photos.latest} />
              ) : (
                <Empty icon="images" title="아직 보여 줄 사진이 없습니다">
                  <p>새 사진을 받으면 저장되는 대로 여기에 보입니다.</p>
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

/** The lines under the title while something goes on or stands still. */
function Doing({ lines }: { lines: readonly Line[] }) {
  return (
    <span className="doing">
      {lines.map(({ as, words }, index) =>
        as === 'text' ? (
          <span key={index}>{words}</span>
        ) : as === 'refused' ? (
          <small key={index} className="refused">
            {words}
          </small>
        ) : (
          <b key={index} data-resting={as === 'resting' ? '' : undefined}>
            {words}
          </b>
        ),
      )}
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
      {byHand === 'soon' ? <span className="page-doing">하던 사진을 마무리하고 엽니다</span> : children}
      {byHand ? (
        <Button {...(byHand === 'open' ? { icon: 'check' as const } : {})} onClick={() => ask({ type: 'close-instagram' })}>
          {byHand === 'open' ? '다 했습니다' : '열지 않기'}
        </Button>
      ) : (
        instagram !== 'away' && (
          <Button icon="hand" title="받는 일을 잠시 멈추고 이 화면을 직접 누르고 입력합니다." onClick={() => ask({ type: 'open-instagram' })}>
            <span className="page-use-words">직접 열기</span>
          </Button>
        )
      )}
    </span>
  );
}

function PageDoing({ words, still }: { words: string | undefined; still: boolean }) {
  return (
    <span className="page-doing" title="보기만 할 수 있습니다. 수집을 방해하지 않도록 눌러도 움직이지 않게 막아 두었습니다." data-live={words && !still ? '' : undefined}>
      {words ? <b key={words}>{words}</b> : '보기 전용'}
    </span>
  );
}

/** Before the page is there, its place says what is waited for. */
function Opening({ run, engine, who }: { run: Run; engine: EngineView; who: string }) {
  return (
    <ol className="opening" aria-label="시작하는 중">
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
      프로필 추가
    </Button>
  );
  return (
    <Panel title="프로필" className="next" action={add}>
      <Picker
        label="프로필"
        items={offered(engine)}
        value={engine.selected}
        locked={engine.switching ? '하던 일을 옮겨 두고 있습니다.' : undefined}
        onPick={(name) => ask(name ? { type: 'select-profile', name } : { type: 'all-profiles' })}
      />
    </Panel>
  );
}

function FactsLine({ facts, onSkipped }: { facts: readonly ScreenFact[]; onSkipped: () => void }) {
  return <Facts way="line" className="facts" facts={facts.map(({ skipped, ...fact }) => (skipped ? { ...fact, value: <button onClick={onSkipped}>{fact.value}</button> } : fact))} />;
}
