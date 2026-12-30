import { useLayoutEffect, useState } from 'react';
import { Button, PaceSettings, PageHead, Panel, ProblemNotice, Segmented, SettingRow, Switch, situation } from '../../../../../ui/src';
import { MINUTES, type AppView } from '../../shared/view';
import { paceCommands } from '../../shared/presentation';
import { ask, platform } from '../parts/bridge';
import { Connections } from '../connecting/Connections';
import { DroppedPhotos } from './DroppedPhotos';
import { Enroll } from '../connecting/Enroll';
import { useEscape } from '../parts/hooks';
import { PhotoChoice } from './PhotoChoice';
import { PhotoLine } from './PhotoLine';

export function Settings({ view, onCollect }: { view: AppView; /** The sign-in is on the collect screen. */ onCollect: () => void }) {
  const { engine, choice, trial } = view;
  const [page, setPage] = useState<'line' | 'dropped'>();
  // Another page begins at its top, however far down its button was.
  useLayoutEffect(() => {
    window.scrollTo(0, 0);
  }, [page]);
  const back = () => setPage(undefined);
  useEscape(page !== undefined, back);
  if (page === 'line' && choice) return <PhotoLine choice={choice} trial={trial} onBack={back} />;
  if (page === 'dropped') return <DroppedPhotos profiles={view.directory} found={view.dropped ?? 0} now={engine.photos.counts.noPerson} onBack={back} />;
  return (
    <main className="settings-page" data-screen="">
      <PageHead title="설정" lead="아무것도 바꾸지 않아도 잘 동작합니다." />
      {view.mismatch && <ProblemNotice words={situation(view.mismatch)} />}
      {engine.joining.needed && (
        <Panel title="서버 연결">
          <Enroll joining={engine.joining} />
        </Panel>
      )}
      <div className="settings-pair">
        <Collecting view={view} />
        <Connections view={view} onCollect={onCollect} />
      </div>
      {choice && <PhotoChoice view={choice} dropped={view.dropped ?? 0} onDraw={() => setPage('line')} onDropped={() => setPage('dropped')} />}
      <div className="settings-pair">
        <Looks view={view} />
        <Kept view={view} />
      </div>
    </main>
  );
}

function Collecting({ view: { speed, settings } }: { view: AppView }) {
  return (
    <Panel title="수집">
      {speed && <PaceSettings pace={speed} busy={speed.busy} onChange={(change) => paceCommands(change).forEach(ask)} />}
      <SettingRow title={platform() === 'windows' ? 'PC를 켜면 자동으로 이어서 수집' : 'Mac을 켜면 자동으로 이어서 수집'} note="앱이 저절로 켜져 하던 수집을 이어서 합니다. 일시정지한 수집은 그대로 둡니다.">
        <Switch label="켜면 자동으로 이어서 수집" checked={settings.autoResume} onChange={(on) => ask({ type: 'auto-resume', on })} />
      </SettingRow>
      <SettingRow title="수집이 끝나면 알림 받기">
        <Switch label="수집이 끝나면 알림 받기" checked={settings.notify} onChange={(on) => ask({ type: 'notify', on })} />
      </SettingRow>
    </Panel>
  );
}

function Looks({ view: { settings } }: { view: AppView }) {
  return (
    <Panel title="창과 화면">
      <SettingRow title="화면 모양">
        <Segmented
          label="화면 모양"
          value={settings.theme}
          onChange={(theme) => ask({ type: 'theme', theme })}
          options={[
            { value: 'system', label: '시스템' },
            { value: 'light', label: '밝게' },
            { value: 'dark', label: '어둡게' },
          ]}
        />
      </SettingRow>
      <SettingRow title="최소화된 채로 켜기" note="켜거나 새 버전으로 바뀔 때 창이 저절로 올라오지 않습니다.">
        <Switch label="최소화된 채로 켜기" checked={settings.startMinimized} onChange={(on) => ask({ type: 'start-minimized', on })} />
      </SettingRow>
      <SettingRow title="쓰지 않으면 창 최소화하기" note="창만 내려가고 수집은 계속합니다.">
        <Segmented label="쓰지 않으면 창 최소화하기" value={String(settings.autoMinimize)} onChange={(value) => ask({ type: 'auto-minimize', minutes: MINUTES.find((m) => String(m) === value)! })} options={MINUTES.map((m) => ({ value: String(m), label: m ? `${m}분` : '안 함' }))} />
      </SettingRow>
      <SettingRow title="메뉴 아래 계기판 보기">
        <Switch label="메뉴 아래 계기판 보기" checked={settings.ticker} onChange={(on) => ask({ type: 'ticker', on })} />
      </SettingRow>
    </Panel>
  );
}

function Kept({ view: { settings } }: { view: AppView }) {
  return (
    <Panel title="사진과 기록">
      <SettingRow title="저장한 사진" note="서버의 갤러리를 엽니다.">
        <Button icon="external-link" onClick={() => ask({ type: 'server-screen', screen: 'gallery' })}>
          갤러리 열기
        </Button>
      </SettingRow>
      <SettingRow title="서버 화면" note="진행 상황, 사진 정리, 연결된 컴퓨터, 서버의 설정을 봅니다.">
        <Button icon="external-link" onClick={() => ask({ type: 'server-screen', screen: 'progress' })}>
          서버 화면 열기
        </Button>
      </SettingRow>
      <SettingRow title="자세한 기록 남기기" note="문제의 원인을 찾을 때만 켭니다. 다음 수집부터 남깁니다.">
        <Switch label="자세한 기록 남기기" checked={settings.detailedTracing} onChange={(on) => ask({ type: 'detailed-tracing', on })} />
      </SettingRow>
    </Panel>
  );
}
